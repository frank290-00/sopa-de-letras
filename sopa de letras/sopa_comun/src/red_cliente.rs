//! Hilo de red del cliente.
//!
//! La interfaz gráfica nunca toca el socket: le manda [`Comando`]s a este hilo
//! por un canal y recibe [`Evento`]s por otro. Así la ventana no se congela
//! mientras se espera una respuesta del servidor.
//!
//! UDP no garantiza la entrega, así que cada petición se reenvía si la
//! respuesta no llega a tiempo. El servidor reconoce los duplicados (por el
//! número de solicitud o de secuencia) y responde lo mismo.

use std::io::ErrorKind;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::azar::Azar;
use crate::protocolo::{Mensaje, Veredicto, TAM_BUFFER};
use crate::tablero::{Letras, Seleccion};

pub enum Comando {
    /// Lo envía el botón «Comenzar partida»: crea un socket de datagrama nuevo.
    Iniciar {
        servidor: String,
        puerto: u16,
        nombre: String,
    },
    Palabra(Seleccion),
    Terminar {
        tiempo_ms: u64,
    },
}

#[derive(Debug)]
pub enum Evento {
    Tablero {
        partida: u32,
        letras: Letras,
        palabras: Vec<String>,
        servidor: SocketAddr,
        local: SocketAddr,
    },
    Validacion {
        veredicto: Veredicto,
        palabra: String,
        seleccion: Seleccion,
        encontradas: u8,
        total: u8,
    },
    Resultado {
        tiempo_ms: u64,
        tiempo_servidor_ms: u64,
    },
    Error(String),
}

#[derive(Clone, Copy)]
pub struct Reintentos {
    pub intentos: u32,
    pub espera: Duration,
}

impl Default for Reintentos {
    fn default() -> Self {
        Reintentos {
            intentos: 5,
            espera: Duration::from_millis(700),
        }
    }
}

struct Sesion {
    socket: UdpSocket,
    servidor: SocketAddr,
    partida: u32,
    secuencia: u16,
}

/// Arranca el hilo de red. `avisar` se llama cada vez que hay un evento nuevo
/// (la interfaz lo usa para redibujarse).
pub fn iniciar_hilo(
    reintentos: Reintentos,
    avisar: impl Fn() + Send + 'static,
) -> (Sender<Comando>, Receiver<Evento>) {
    let (tx_comando, rx_comando) = channel::<Comando>();
    let (tx_evento, rx_evento) = channel::<Evento>();

    thread::Builder::new()
        .name("red-cliente".into())
        .spawn(move || {
            let enviar = |e: Evento| {
                let _ = tx_evento.send(e);
                avisar();
            };
            let mut sesion: Option<Sesion> = None;

            for comando in rx_comando {
                match comando {
                    Comando::Iniciar {
                        servidor,
                        puerto,
                        nombre,
                    } => {
                        sesion = None;
                        match iniciar_partida(&servidor, puerto, &nombre, reintentos) {
                            Ok((s, evento)) => {
                                sesion = Some(s);
                                enviar(evento);
                            }
                            Err(e) => enviar(Evento::Error(e)),
                        }
                    }
                    Comando::Palabra(seleccion) => {
                        let Some(s) = sesion.as_mut() else { continue };
                        s.secuencia = s.secuencia.wrapping_add(1);
                        let (partida, secuencia) = (s.partida, s.secuencia);
                        let peticion = Mensaje::PalabraEncontrada {
                            partida,
                            secuencia,
                            seleccion,
                        };
                        let r = pedir(&s.socket, s.servidor, &peticion, reintentos, |m| {
                            matches!(m, Mensaje::Validacion { partida: p, secuencia: q, .. }
                                if *p == partida && *q == secuencia)
                        });
                        match r {
                            Ok(Mensaje::Validacion {
                                veredicto,
                                palabra,
                                seleccion,
                                encontradas,
                                total,
                                ..
                            }) => enviar(Evento::Validacion {
                                veredicto,
                                palabra,
                                seleccion,
                                encontradas,
                                total,
                            }),
                            Ok(_) => {}
                            Err(e) => enviar(Evento::Error(e)),
                        }
                    }
                    Comando::Terminar { tiempo_ms } => {
                        let Some(s) = sesion.as_ref() else { continue };
                        let partida = s.partida;
                        let peticion = Mensaje::FinJuego { partida, tiempo_ms };
                        let r = pedir(
                            &s.socket,
                            s.servidor,
                            &peticion,
                            reintentos,
                            |m| matches!(m, Mensaje::Resultado { partida: p, .. } if *p == partida),
                        );
                        match r {
                            Ok(Mensaje::Resultado {
                                tiempo_ms,
                                tiempo_servidor_ms,
                                ..
                            }) => enviar(Evento::Resultado {
                                tiempo_ms,
                                tiempo_servidor_ms,
                            }),
                            Ok(_) => {}
                            Err(e) => enviar(Evento::Error(e)),
                        }
                    }
                }
            }
        })
        .expect("no se pudo crear el hilo de red");

    (tx_comando, rx_evento)
}

fn iniciar_partida(
    servidor: &str,
    puerto: u16,
    nombre: &str,
    reintentos: Reintentos,
) -> Result<(Sesion, Evento), String> {
    let destino = (servidor.trim(), puerto)
        .to_socket_addrs()
        .map_err(|e| format!("No se pudo resolver «{servidor}»: {e}"))?
        .find(|a| a.is_ipv4())
        .ok_or_else(|| format!("«{servidor}» no tiene dirección IPv4"))?;

    // Puerto 0: el sistema operativo asigna un puerto efímero libre.
    let socket =
        UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("No se pudo crear el socket: {e}"))?;
    let local = socket.local_addr().map_err(|e| e.to_string())?;

    let solicitud = Azar::desde_reloj(local.port() as u64).siguiente() as u32;
    let peticion = Mensaje::SolicitarPartida {
        solicitud,
        nombre: nombre.trim().to_string(),
    };
    let respuesta = pedir(
        &socket,
        destino,
        &peticion,
        reintentos,
        |m| matches!(m, Mensaje::Tablero { solicitud: s, .. } if *s == solicitud),
    )?;

    match respuesta {
        Mensaje::Tablero {
            partida,
            letras,
            palabras,
            ..
        } => Ok((
            Sesion {
                socket,
                servidor: destino,
                partida,
                secuencia: 0,
            },
            Evento::Tablero {
                partida,
                letras,
                palabras,
                servidor: destino,
                local,
            },
        )),
        _ => Err("Respuesta inesperada del servidor".into()),
    }
}

/// Envía `peticion` y espera una respuesta que cumpla `acepta`.
/// Si no llega en `espera`, reenvía el mismo datagrama (hasta `intentos` veces).
fn pedir(
    socket: &UdpSocket,
    destino: SocketAddr,
    peticion: &Mensaje,
    reintentos: Reintentos,
    acepta: impl Fn(&Mensaje) -> bool,
) -> Result<Mensaje, String> {
    let datos = peticion.codificar();
    let mut buf = [0u8; TAM_BUFFER];

    for _ in 0..reintentos.intentos {
        socket
            .send_to(&datos, destino)
            .map_err(|e| format!("No se pudo enviar el datagrama: {e}"))?;
        let limite = Instant::now() + reintentos.espera;

        loop {
            let restante = limite.saturating_duration_since(Instant::now());
            if restante.is_zero() {
                break;
            }
            let _ = socket.set_read_timeout(Some(restante));
            match socket.recv_from(&mut buf) {
                Ok((n, origen)) => {
                    if origen != destino {
                        continue; // Datagrama de alguien más: se ignora.
                    }
                    match Mensaje::decodificar(&buf[..n]) {
                        Ok(Mensaje::Error { mensaje }) => {
                            return Err(format!("El servidor respondió: {mensaje}"))
                        }
                        Ok(m) if acepta(&m) => return Ok(m),
                        _ => continue, // Respuesta repetida o atrasada.
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
                // En Windows, si el puerto destino está cerrado llega un ICMP
                // «port unreachable» que se reporta como ConnectionReset.
                Err(e) if e.kind() == ErrorKind::ConnectionReset => {
                    thread::sleep(restante);
                    break;
                }
                Err(e) => return Err(format!("Error al recibir: {e}")),
            }
        }
    }
    Err(format!(
        "El servidor {destino} no respondió ({} intentos). ¿Está encendido y el puerto es correcto?",
        reintentos.intentos
    ))
}
