//! Pruebas de extremo a extremo: servidor real + hilo de red del cliente real,
//! comunicándose por UDP en 127.0.0.1. Solo falta la ventana.

use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::thread;
use std::time::Duration;

use sopa_comun::protocolo::Veredicto;
use sopa_comun::red_cliente::{iniciar_hilo, Comando, Evento, Reintentos};
use sopa_comun::tablero::{buscar, Celda, Seleccion};

fn arrancar_servidor(nombre_prueba: &str) -> (SocketAddr, PathBuf) {
    let ruta = std::env::temp_dir().join(format!(
        "tiempos-{nombre_prueba}-{}.txt",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&ruta);
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let dir = socket.local_addr().unwrap();
    let config = servidor::Config {
        ruta_tiempos: ruta.clone(),
        inactividad: Duration::from_secs(60),
    };
    thread::spawn(move || servidor::ejecutar(socket, config).unwrap());
    (dir, ruta)
}

fn esperar(rx: &Receiver<Evento>) -> Evento {
    rx.recv_timeout(Duration::from_secs(20))
        .expect("el cliente no recibió respuesta")
}

/// Juega una partida completa y devuelve el tiempo reportado.
fn jugar(servidor: SocketAddr, nombre: &str, reintentos: Reintentos, extra: bool) -> u64 {
    let (tx, rx) = iniciar_hilo(reintentos, || {});
    tx.send(Comando::Iniciar {
        servidor: servidor.ip().to_string(),
        puerto: servidor.port(),
        nombre: nombre.into(),
    })
    .unwrap();
    let (letras, palabras) = match esperar(&rx) {
        Evento::Tablero {
            letras, palabras, ..
        } => (letras, palabras),
        otro => panic!("se esperaba el tablero, llegó {otro:?}"),
    };
    assert_eq!(palabras.len(), 10);

    if extra {
        // Una selección que no es palabra.
        tx.send(Comando::Palabra(Seleccion {
            inicio: Celda::new(0, 0),
            fin: Celda::new(0, 1),
        }))
        .unwrap();
        assert!(matches!(
            esperar(&rx),
            Evento::Validacion {
                veredicto: Veredicto::Incorrecta,
                ..
            }
        ));
        // Terminar antes de tiempo: el servidor lo rechaza.
        tx.send(Comando::Terminar { tiempo_ms: 1 }).unwrap();
        match esperar(&rx) {
            Evento::Error(e) => assert!(e.contains("faltan"), "{e}"),
            otro => panic!("{otro:?}"),
        }
    }

    for (i, p) in palabras.iter().enumerate() {
        let mut sel = buscar(&letras, p).expect("la palabra debe estar en el tablero");
        if i % 2 == 1 {
            // Seleccionar al revés también debe valer.
            sel = Seleccion {
                inicio: sel.fin,
                fin: sel.inicio,
            };
        }
        tx.send(Comando::Palabra(sel)).unwrap();
        match esperar(&rx) {
            Evento::Validacion {
                veredicto,
                palabra,
                encontradas,
                total,
                ..
            } => {
                assert_eq!(veredicto, Veredicto::Correcta, "{p}");
                assert_eq!(&palabra, p);
                assert_eq!(encontradas as usize, i + 1);
                assert_eq!(total, 10);
            }
            otro => panic!("{otro:?}"),
        }
        if extra && i == 0 {
            tx.send(Comando::Palabra(sel)).unwrap();
            assert!(matches!(
                esperar(&rx),
                Evento::Validacion {
                    veredicto: Veredicto::Repetida,
                    ..
                }
            ));
        }
    }

    let tiempo = 12_345 + nombre.len() as u64;
    tx.send(Comando::Terminar { tiempo_ms: tiempo }).unwrap();
    match esperar(&rx) {
        Evento::Resultado { tiempo_ms, .. } => assert_eq!(tiempo_ms, tiempo),
        otro => panic!("{otro:?}"),
    }
    tiempo
}

#[test]
fn partida_completa_y_archivo_de_tiempos() {
    let (dir, ruta) = arrancar_servidor("completa");
    jugar(dir, "Equipo 1", Reintentos::default(), true);
    let contenido = std::fs::read_to_string(&ruta).unwrap();
    assert_eq!(
        contenido,
        "JUGADOR\tTIEMPO\tSEGUNDOS\nEquipo 1\t00:12.353\t12.353\n"
    );
}

#[test]
fn varios_clientes_al_mismo_tiempo() {
    let (dir, ruta) = arrancar_servidor("concurrente");
    let hilos: Vec<_> = (0..5)
        .map(|i| {
            thread::spawn(move || jugar(dir, &format!("Jugador {i}"), Reintentos::default(), false))
        })
        .collect();
    for h in hilos {
        h.join().unwrap();
    }
    let contenido = std::fs::read_to_string(&ruta).unwrap();
    assert_eq!(contenido.lines().count(), 6, "{contenido}");
}

#[test]
fn sigue_funcionando_si_se_pierden_datagramas() {
    let (dir, ruta) = arrancar_servidor("perdidas");
    let proxy = proxy_con_perdidas(dir);
    let reintentos = Reintentos {
        intentos: 10,
        espera: Duration::from_millis(150),
    };
    jugar(proxy, "Con pérdidas", reintentos, true);
    let contenido = std::fs::read_to_string(&ruta).unwrap();
    // Aunque se reenvíen datagramas, el tiempo se registra una sola vez.
    assert_eq!(contenido.lines().count(), 2, "{contenido}");
}

#[test]
fn servidor_apagado_da_error_claro() {
    let libre = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap(); // se cierra al salir
    let (tx, rx) = iniciar_hilo(
        Reintentos {
            intentos: 2,
            espera: Duration::from_millis(100),
        },
        || {},
    );
    tx.send(Comando::Iniciar {
        servidor: "127.0.0.1".into(),
        puerto: libre.port(),
        nombre: "x".into(),
    })
    .unwrap();
    match esperar(&rx) {
        Evento::Error(e) => assert!(e.contains("no respondió"), "{e}"),
        otro => panic!("{otro:?}"),
    }
}

#[test]
fn datagrama_basura_recibe_error_y_el_servidor_sigue() {
    let (dir, _) = arrancar_servidor("basura");
    let s = UdpSocket::bind("127.0.0.1:0").unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    s.send_to(b"HOLA", dir).unwrap();
    let mut buf = [0u8; 512];
    let (n, _) = s.recv_from(&mut buf).unwrap();
    let texto = String::from_utf8_lossy(&buf[..n]);
    assert!(texto.contains("inválido"), "{texto}");
    jugar(dir, "Después", Reintentos::default(), false);
}

/// Reenvía datagramas entre cliente y servidor, tirando 1 de cada 3.
fn proxy_con_perdidas(servidor: SocketAddr) -> SocketAddr {
    let s = UdpSocket::bind("127.0.0.1:0").unwrap();
    let dir = s.local_addr().unwrap();
    thread::spawn(move || {
        let mut buf = [0u8; 2048];
        let mut cliente: Option<SocketAddr> = None;
        let mut contador = 0u32;
        loop {
            let (n, origen) = s.recv_from(&mut buf).unwrap();
            contador += 1;
            if contador % 3 == 0 {
                continue; // perdido
            }
            if origen == servidor {
                if let Some(c) = cliente {
                    let _ = s.send_to(&buf[..n], c);
                }
            } else {
                cliente = Some(origen);
                let _ = s.send_to(&buf[..n], servidor);
            }
        }
    });
    dir
}
