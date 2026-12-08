//! Código compartido por el servidor y el cliente de la Sopa de letras.
//!
//! - [`azar`]: generador de números pseudoaleatorios (sin dependencias externas).
//! - [`tablero`]: tablero de 15 x 15, colocación de palabras y validación.
//! - [`protocolo`]: formato binario de los datagramas UDP.
//! - [`red_cliente`]: hilo de red del cliente (envío con reintentos).
//!
//! Solo usa la biblioteca estándar de Rust (`std::net::UdpSocket`, `std::thread`).

pub mod azar;
pub mod protocolo;
pub mod red_cliente;
pub mod tablero;

/// Formatea milisegundos como `MM:SS.mmm`.
pub fn formatear_tiempo(ms: u64) -> String {
    let minutos = ms / 60_000;
    let segundos = (ms / 1000) % 60;
    let milis = ms % 1000;
    format!("{minutos:02}:{segundos:02}.{milis:03}")
}

#[cfg(test)]
mod pruebas {
    use super::formatear_tiempo;

    #[test]
    fn formato_de_tiempo() {
        assert_eq!(formatear_tiempo(0), "00:00.000");
        assert_eq!(formatear_tiempo(83_456), "01:23.456");
    }
}
