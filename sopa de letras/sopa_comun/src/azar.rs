//! Generador pseudoaleatorio xorshift64*.
//!
//! Basta para colocar palabras y rellenar letras; no es criptográfico.

use std::time::{SystemTime, UNIX_EPOCH};

pub struct Azar(u64);

impl Azar {
    pub fn con_semilla(semilla: u64) -> Self {
        // El estado nunca puede ser 0 en xorshift.
        Azar(if semilla == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            semilla
        })
    }

    /// Semilla tomada del reloj, mezclada con `extra` para que dos partidas
    /// creadas en el mismo instante no reciban el mismo tablero.
    pub fn desde_reloj(extra: u64) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1);
        Self::con_semilla(nanos ^ extra.wrapping_mul(0x2545_F491_4F6C_DD1D))
    }

    pub fn siguiente(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Entero en `0..n`.
    pub fn rango(&mut self, n: usize) -> usize {
        (self.siguiente() % n as u64) as usize
    }
}
