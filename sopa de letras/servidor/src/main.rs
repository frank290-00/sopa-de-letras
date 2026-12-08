//! Servidor de la Sopa de letras.
//!
//! Uso:  servidor [puerto] [archivo_de_tiempos]
//!       (por defecto: puerto 5000 y tiempos.txt)

use std::net::UdpSocket;
use std::path::PathBuf;
use std::time::Duration;

fn main() {
    let mut args = std::env::args().skip(1);
    let puerto: u16 = match args.next() {
        Some(p) => match p.parse() {
            Ok(p) => p,
            Err(_) => {
                eprintln!("Puerto inválido: «{p}». Uso: servidor [puerto] [archivo_de_tiempos]");
                std::process::exit(2);
            }
        },
        None => 5000,
    };
    let ruta_tiempos = PathBuf::from(args.next().unwrap_or_else(|| "tiempos.txt".into()));

    println!("==============================================");
    println!("  SOPA DE LETRAS · SERVIDOR UDP");
    println!("  Redes 5CV50 · Equipo 1");
    println!("==============================================");

    // 0.0.0.0: escucha en todas las interfaces (localhost y la red local).
    let socket = match UdpSocket::bind(("0.0.0.0", puerto)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("No se pudo abrir el puerto {puerto}/udp: {e}");
            eprintln!("¿Ya hay otro servidor abierto en ese puerto?");
            std::process::exit(1);
        }
    };
    println!("Escuchando datagramas en 0.0.0.0:{puerto}/udp");
    println!("Archivo de tiempos: {}", ruta_tiempos.display());
    println!("(Ctrl+C para detener)\n");

    let config = servidor::Config {
        ruta_tiempos,
        inactividad: Duration::from_secs(15 * 60),
    };
    if let Err(e) = servidor::ejecutar(socket, config) {
        eprintln!("Error en el servidor: {e}");
        std::process::exit(1);
    }
}
