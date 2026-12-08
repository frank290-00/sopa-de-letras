//! Lógica del servidor.
//!
//! Estructura de hilos:
//!
//! ```text
//!                       ┌──────────────► hilo partida-1 ──┐
//!  datagramas ──► hilo  │  (canal mpsc)                   │ send_to()
//!  (puerto UDP)  receptor ─────────────► hilo partida-2 ──┼──────────► clientes
//!                       │                                 │
//!                       └──────────────► hilo partida-N ──┘
//! ```
//!
//! - El hilo **receptor** (el principal) es el único que llama a `recv_from`.
//!   Decodifica cada datagrama y lo reparte a la partida que le corresponde.
//! - Cada **partida** corre en su propio hilo: genera el tablero, valida las
//!   palabras, envía las actualizaciones y registra el tiempo final. Todos los
//!   hilos comparten el mismo socket (`Arc<UdpSocket>`): `send_to` es seguro
//!   entre hilos.
//! - El archivo de tiempos se protege con un `Mutex` para que dos partidas que
//!   terminan al mismo tiempo no mezclen sus líneas.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use sopa_comun::azar::Azar;
use sopa_comun::formatear_tiempo;
use sopa_comun::protocolo::{Mensaje, Veredicto, TAM_BUFFER};
use sopa_comun::tablero::{leer, Seleccion, Tablero, PALABRAS};

pub struct Config {
    pub ruta_tiempos: PathBuf,
    /// Una partida sin mensajes durante este tiempo se cierra.
    pub inactividad: Duration,
}

/// Cuánto sigue vivo el hilo de una partida terminada, para poder reenviar el
/// resultado si el datagrama se perdió y el cliente vuelve a preguntar.
const GRACIA_FINAL: Duration = Duration::from_secs(30);

/// Lo que el hilo receptor sabe de cada partida activa.
struct Partida {
    cliente: SocketAddr,
    buzon: Sender<Mensaje>,
}

/// Bucle principal del servidor (hilo receptor).
pub fn ejecutar(socket: UdpSocket, config: Config) -> io::Result<()> {
    // Con un tiempo límite, recv_from despierta cada segundo y se pueden
    // limpiar las partidas que ya terminaron.
    socket.set_read_timeout(Some(Duration::from_secs(1)))?;
    let socket = Arc::new(socket);
    let archivo = Arc::new(Mutex::new(config.ruta_tiempos));

    let mut partidas: HashMap<u32, Partida> = HashMap::new();
    let mut solicitudes: HashMap<(SocketAddr, u32), u32> = HashMap::new();
    let mut siguiente_id: u32 = 1;
    let (tx_terminadas, rx_terminadas) = channel::<u32>();
    let mut buf = [0u8; TAM_BUFFER];

    log("Hilo receptor listo");
    loop {
        while let Ok(id) = rx_terminadas.try_recv() {
            partidas.remove(&id);
            solicitudes.retain(|_, p| *p != id);
            log(&format!(
                "Partida {id} liberada · partidas activas: {}",
                partidas.len()
            ));
        }

        let (n, origen) = match socket.recv_from(&mut buf) {
            Ok(r) => r,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
            // Windows avisa con ConnectionReset cuando un envío anterior llegó a
            // un puerto cerrado (el cliente ya salió). No es un error del servidor.
            Err(e) if e.kind() == ErrorKind::ConnectionReset => continue,
            Err(e) => return Err(e),
        };

        let mensaje = match Mensaje::decodificar(&buf[..n]) {
            Ok(m) => m,
            Err(e) => {
                log(&format!("Datagrama inválido de {origen} ({n} bytes): {e}"));
                responder_error(&socket, origen, &format!("datagrama inválido: {e}"));
                continue;
            }
        };
        log(&format!("◄ {} de {origen} ({n} bytes)", mensaje.nombre()));

        match mensaje {
            Mensaje::SolicitarPartida {
                solicitud,
                ref nombre,
            } => {
                // ¿Es un reenvío de una petición que ya atendimos?
                if let Some(p) = solicitudes
                    .get(&(origen, solicitud))
                    .and_then(|id| partidas.get(id))
                {
                    let _ = p.buzon.send(mensaje.clone());
                    continue;
                }
                let id = siguiente_id;
                siguiente_id = siguiente_id.wrapping_add(1).max(1);
                let (tx, rx) = channel();
                let datos = DatosPartida {
                    id,
                    nombre: limpiar_nombre(nombre),
                    cliente: origen,
                    socket: Arc::clone(&socket),
                    archivo: Arc::clone(&archivo),
                    inactividad: config.inactividad,
                };
                let aviso = tx_terminadas.clone();
                let lanzado =
                    thread::Builder::new()
                        .name(format!("partida-{id}"))
                        .spawn(move || {
                            hilo_partida(datos, rx);
                            let _ = aviso.send(id);
                        });
                if let Err(e) = lanzado {
                    log(&format!("No se pudo crear el hilo de la partida: {e}"));
                    responder_error(&socket, origen, "el servidor no pudo crear la partida");
                    continue;
                }
                let _ = tx.send(mensaje.clone());
                partidas.insert(
                    id,
                    Partida {
                        cliente: origen,
                        buzon: tx,
                    },
                );
                solicitudes.insert((origen, solicitud), id);
                log(&format!(
                    "Hilo partida-{id} creado · partidas activas: {}",
                    partidas.len()
                ));
            }
            Mensaje::PalabraEncontrada { partida, .. } | Mensaje::FinJuego { partida, .. } => {
                match partidas.get(&partida) {
                    // Solo el cliente que abrió la partida puede jugarla.
                    Some(p) if p.cliente == origen => {
                        let _ = p.buzon.send(mensaje);
                    }
                    _ => responder_error(
                        &socket,
                        origen,
                        &format!("la partida {partida} no existe o ya terminó"),
                    ),
                }
            }
            otro => responder_error(
                &socket,
                origen,
                &format!("mensaje {} no esperado", otro.nombre()),
            ),
        }
    }
}

struct DatosPartida {
    id: u32,
    nombre: String,
    cliente: SocketAddr,
    socket: Arc<UdpSocket>,
    archivo: Arc<Mutex<PathBuf>>,
    inactividad: Duration,
}

/// Hilo de una partida: genera el tablero, valida palabras y cierra el juego.
fn hilo_partida(d: DatosPartida, buzon: Receiver<Mensaje>) {
    let mut azar = Azar::desde_reloj(d.id as u64);
    let tablero = match Tablero::generar(&PALABRAS, &mut azar) {
        Ok(t) => t,
        Err(e) => {
            log(&e);
            responder_error(&d.socket, d.cliente, &e);
            return;
        }
    };
    let palabras: Vec<String> = PALABRAS.iter().map(|p| p.to_string()).collect();
    let mut encontradas = vec![false; palabras.len()];
    // Respuestas ya enviadas, por número de secuencia: si el cliente reenvía
    // una palabra (porque se perdió la respuesta) se repite la misma.
    let mut respondidas: HashMap<u16, Vec<u8>> = HashMap::new();
    let mut resultado: Option<Vec<u8>> = None;
    let mut tablero_bytes: Option<Vec<u8>> = None;
    let mut inicio = Instant::now();

    log(&format!(
        "Jugador «{}» desde {} · tablero generado:",
        d.nombre, d.cliente
    ));
    for linea in tablero.a_texto().lines() {
        println!("      {linea}");
    }
    let soluciones: Vec<String> = tablero
        .ubicaciones
        .iter()
        .map(|(p, s)| {
            format!(
                "{p} ({},{})→({},{})",
                s.inicio.fila, s.inicio.col, s.fin.fila, s.fin.col
            )
        })
        .collect();
    println!("      Soluciones: {}", soluciones.join(", "));

    loop {
        let espera = if resultado.is_some() {
            GRACIA_FINAL
        } else {
            d.inactividad
        };
        let mensaje = match buzon.recv_timeout(espera) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout) => {
                if resultado.is_none() {
                    log(&format!("Partida {} cerrada por inactividad", d.id));
                }
                break;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };

        match mensaje {
            Mensaje::SolicitarPartida { solicitud, .. } => {
                let bytes = tablero_bytes.get_or_insert_with(|| {
                    // El cronómetro del servidor arranca al enviar el tablero.
                    inicio = Instant::now();
                    Mensaje::Tablero {
                        solicitud,
                        partida: d.id,
                        letras: tablero.letras,
                        palabras: palabras.clone(),
                    }
                    .codificar()
                });
                enviar(&d.socket, d.cliente, bytes, "TABLERO");
            }

            Mensaje::PalabraEncontrada {
                secuencia,
                seleccion,
                ..
            } => {
                if let Some(bytes) = respondidas.get(&secuencia) {
                    enviar(&d.socket, d.cliente, bytes, "VALIDACION (reenvío)");
                    continue;
                }
                let (veredicto, palabra) =
                    validar(&tablero, &palabras, &mut encontradas, &seleccion);
                let total_encontradas = encontradas.iter().filter(|e| **e).count();
                log(&format!(
                    "Palabra #{secuencia}: «{}» → {veredicto:?} ({total_encontradas}/{})",
                    leer(&tablero.letras, &seleccion)
                        .unwrap_or_else(|| "selección inválida".into()),
                    palabras.len()
                ));
                let bytes = Mensaje::Validacion {
                    partida: d.id,
                    secuencia,
                    veredicto,
                    palabra,
                    seleccion,
                    encontradas: total_encontradas as u8,
                    total: palabras.len() as u8,
                }
                .codificar();
                enviar(&d.socket, d.cliente, &bytes, "VALIDACION");
                respondidas.insert(secuencia, bytes);
            }

            Mensaje::FinJuego { tiempo_ms, .. } => {
                if let Some(bytes) = &resultado {
                    enviar(&d.socket, d.cliente, bytes, "RESULTADO (reenvío)");
                    continue;
                }
                let faltan = encontradas.iter().filter(|e| !**e).count();
                if faltan > 0 {
                    responder_error(
                        &d.socket,
                        d.cliente,
                        &format!("aún faltan {faltan} palabras"),
                    );
                    continue;
                }
                let tiempo_servidor_ms = inicio.elapsed().as_millis() as u64;
                log(&format!(
                    "¡Partida {} terminada! {} · tiempo del cliente {} · medido por el servidor {}",
                    d.id,
                    d.nombre,
                    formatear_tiempo(tiempo_ms),
                    formatear_tiempo(tiempo_servidor_ms)
                ));
                match registrar_tiempo(&d.archivo, &d.nombre, tiempo_ms) {
                    Ok(ruta) => log(&format!("Registro guardado en {ruta}")),
                    Err(e) => log(&format!("No se pudo escribir el archivo de tiempos: {e}")),
                }
                let bytes = Mensaje::Resultado {
                    partida: d.id,
                    tiempo_ms,
                    tiempo_servidor_ms,
                }
                .codificar();
                enviar(&d.socket, d.cliente, &bytes, "RESULTADO");
                resultado = Some(bytes);
            }

            _ => {}
        }
    }
}

/// Valida la selección contra las palabras que faltan (al derecho o al revés).
fn validar(
    tablero: &Tablero,
    palabras: &[String],
    encontradas: &mut [bool],
    seleccion: &Seleccion,
) -> (Veredicto, String) {
    let Some(leida) = leer(&tablero.letras, seleccion) else {
        return (Veredicto::Incorrecta, String::new());
    };
    let al_reves: String = leida.chars().rev().collect();
    for (i, p) in palabras.iter().enumerate() {
        if *p == leida || *p == al_reves {
            if encontradas[i] {
                return (Veredicto::Repetida, p.clone());
            }
            encontradas[i] = true;
            return (Veredicto::Correcta, p.clone());
        }
    }
    (Veredicto::Incorrecta, String::new())
}

/// Agrega una línea al archivo de tiempos: nombre y tiempo del jugador.
fn registrar_tiempo(archivo: &Mutex<PathBuf>, nombre: &str, tiempo_ms: u64) -> io::Result<String> {
    let ruta = archivo.lock().unwrap_or_else(|e| e.into_inner());
    let nuevo = std::fs::metadata(&*ruta)
        .map(|m| m.len() == 0)
        .unwrap_or(true);
    let mut f = OpenOptions::new().create(true).append(true).open(&*ruta)?;
    if nuevo {
        writeln!(f, "JUGADOR\tTIEMPO\tSEGUNDOS")?;
    }
    writeln!(
        f,
        "{nombre}\t{}\t{:.3}",
        formatear_tiempo(tiempo_ms),
        tiempo_ms as f64 / 1000.0
    )?;
    Ok(ruta.display().to_string())
}

fn limpiar_nombre(nombre: &str) -> String {
    let limpio: String = nombre
        .chars()
        .map(|c| if c.is_control() || c == '\t' { ' ' } else { c })
        .take(30)
        .collect::<String>()
        .trim()
        .to_string();
    if limpio.is_empty() {
        "Anónimo".into()
    } else {
        limpio
    }
}

fn enviar(socket: &UdpSocket, destino: SocketAddr, bytes: &[u8], que: &str) {
    match socket.send_to(bytes, destino) {
        Ok(n) => log(&format!("► {que} a {destino} ({n} bytes)")),
        Err(e) => log(&format!("Error al enviar {que} a {destino}: {e}")),
    }
}

fn responder_error(socket: &UdpSocket, destino: SocketAddr, texto: &str) {
    let bytes = Mensaje::Error {
        mensaje: texto.to_string(),
    }
    .codificar();
    enviar(socket, destino, &bytes, &format!("ERROR «{texto}»"));
}

/// Imprime con la marca de tiempo desde que arrancó el servidor y el nombre
/// del hilo que escribe, para que se vea qué hilo atiende cada cosa.
fn log(texto: &str) {
    static ARRANQUE: OnceLock<Instant> = OnceLock::new();
    let t = ARRANQUE.get_or_init(Instant::now).elapsed().as_millis() as u64;
    let hilo = thread::current();
    let nombre = hilo.name().unwrap_or("receptor");
    let nombre = if nombre == "main" { "receptor" } else { nombre };
    println!("[{}] [{nombre:<10}] {texto}", formatear_tiempo(t));
}
