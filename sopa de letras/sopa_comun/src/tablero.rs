//! Tablero de 15 x 15: colocación aleatoria de palabras y validación.

use crate::azar::Azar;

/// Filas y columnas del tablero.
pub const TAM: usize = 15;

/// Palabras del tema de la exposición del equipo 1 (Redes y conectividad).
pub const PALABRAS: [&str; 10] = [
    "SOCKET",
    "DATAGRAMA",
    "HANDSHAKE",
    "PUERTO",
    "SERVIDOR",
    "CLIENTE",
    "PAQUETE",
    "PROTOCOLO",
    "ENDIANNESS",
    "CONCURRENTE",
];

/// Las 8 direcciones (fila, columna): horizontal, vertical y diagonales,
/// cada una al derecho y al revés.
pub const DIRECCIONES: [(i32, i32); 8] = [
    (0, 1),
    (1, 0),
    (1, 1),
    (-1, 1),
    (0, -1),
    (-1, 0),
    (-1, -1),
    (1, -1),
];

pub type Letras = [[u8; TAM]; TAM];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Celda {
    pub fila: u8,
    pub col: u8,
}

impl Celda {
    pub fn new(fila: usize, col: usize) -> Self {
        Celda {
            fila: fila as u8,
            col: col as u8,
        }
    }

    pub fn dentro(&self) -> bool {
        (self.fila as usize) < TAM && (self.col as usize) < TAM
    }
}

/// Una selección va de una celda inicial a una final en línea recta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seleccion {
    pub inicio: Celda,
    pub fin: Celda,
}

impl Seleccion {
    /// Celdas que cubre la selección, o `None` si no es una línea
    /// horizontal, vertical o diagonal (o se sale del tablero).
    pub fn celdas(&self) -> Option<Vec<Celda>> {
        if !self.inicio.dentro() || !self.fin.dentro() {
            return None;
        }
        let df = self.fin.fila as i32 - self.inicio.fila as i32;
        let dc = self.fin.col as i32 - self.inicio.col as i32;
        if df != 0 && dc != 0 && df.abs() != dc.abs() {
            return None;
        }
        let pasos = df.abs().max(dc.abs());
        let (sf, sc) = (df.signum(), dc.signum());
        Some(
            (0..=pasos)
                .map(|i| {
                    Celda::new(
                        (self.inicio.fila as i32 + sf * i) as usize,
                        (self.inicio.col as i32 + sc * i) as usize,
                    )
                })
                .collect(),
        )
    }
}

/// Lee las letras que cubre una selección.
pub fn leer(letras: &Letras, sel: &Seleccion) -> Option<String> {
    let celdas = sel.celdas()?;
    Some(
        celdas
            .iter()
            .map(|c| letras[c.fila as usize][c.col as usize] as char)
            .collect(),
    )
}

/// Ajusta la selección que hace el usuario con el ratón a la dirección
/// válida más cercana (de 45 en 45 grados) sin salirse del tablero.
pub fn ajustar_seleccion(inicio: Celda, puntero: Celda) -> Seleccion {
    let df = puntero.fila as i32 - inicio.fila as i32;
    let dc = puntero.col as i32 - inicio.col as i32;
    if df == 0 && dc == 0 {
        return Seleccion {
            inicio,
            fin: inicio,
        };
    }
    let angulo = (df as f64).atan2(dc as f64);
    let octante = (angulo / std::f64::consts::FRAC_PI_4).round() as i32;
    let (sf, sc) = DIRECCION_POR_OCTANTE[octante.rem_euclid(8) as usize];
    let mut largo = df.abs().max(dc.abs());
    loop {
        let f = inicio.fila as i32 + sf * largo;
        let c = inicio.col as i32 + sc * largo;
        if (0..TAM as i32).contains(&f) && (0..TAM as i32).contains(&c) {
            return Seleccion {
                inicio,
                fin: Celda::new(f as usize, c as usize),
            };
        }
        largo -= 1;
    }
}

/// Octante 0 = derecha, 1 = abajo-derecha, ... (sentido de las agujas del
/// reloj, porque la fila crece hacia abajo).
const DIRECCION_POR_OCTANTE: [(i32, i32); 8] = [
    (0, 1),
    (1, 1),
    (1, 0),
    (1, -1),
    (0, -1),
    (-1, -1),
    (-1, 0),
    (-1, 1),
];

pub struct Tablero {
    pub letras: Letras,
    /// Dónde quedó cada palabra (útil para mostrar las soluciones en consola).
    pub ubicaciones: Vec<(String, Seleccion)>,
}

impl Tablero {
    /// Coloca todas las palabras al azar (8 direcciones) y rellena el resto
    /// con letras aleatorias. Si no caben, vuelve a intentar desde cero.
    pub fn generar(palabras: &[&str], azar: &mut Azar) -> Result<Tablero, String> {
        if let Some(p) = palabras.iter().find(|p| p.len() > TAM || p.is_empty()) {
            return Err(format!(
                "La palabra «{p}» no cabe en un tablero de {TAM}x{TAM}"
            ));
        }
        for _ in 0..200 {
            if let Some(t) = Self::intentar(palabras, azar) {
                return Ok(t);
            }
        }
        Err("No fue posible acomodar todas las palabras".into())
    }

    fn intentar(palabras: &[&str], azar: &mut Azar) -> Option<Tablero> {
        let mut letras: Letras = [[0; TAM]; TAM];
        // Las largas primero: son las más difíciles de acomodar.
        let mut orden: Vec<&str> = palabras.to_vec();
        orden.sort_by_key(|p| std::cmp::Reverse(p.len()));

        let mut ubicaciones = Vec::with_capacity(orden.len());
        for palabra in orden {
            let bytes = palabra.as_bytes();
            let n = bytes.len() as i32;
            let mut colocada = false;
            for _ in 0..500 {
                let (df, dc) = DIRECCIONES[azar.rango(DIRECCIONES.len())];
                let f0 = azar.rango(TAM) as i32;
                let c0 = azar.rango(TAM) as i32;
                let (f1, c1) = (f0 + df * (n - 1), c0 + dc * (n - 1));
                if !(0..TAM as i32).contains(&f1) || !(0..TAM as i32).contains(&c1) {
                    continue;
                }
                // Se permite cruzar otra palabra solo si comparten la letra.
                let cabe = (0..n).all(|i| {
                    let actual = letras[(f0 + df * i) as usize][(c0 + dc * i) as usize];
                    actual == 0 || actual == bytes[i as usize]
                });
                if !cabe {
                    continue;
                }
                for i in 0..n {
                    letras[(f0 + df * i) as usize][(c0 + dc * i) as usize] = bytes[i as usize];
                }
                ubicaciones.push((
                    palabra.to_string(),
                    Seleccion {
                        inicio: Celda::new(f0 as usize, c0 as usize),
                        fin: Celda::new(f1 as usize, c1 as usize),
                    },
                ));
                colocada = true;
                break;
            }
            if !colocada {
                return None;
            }
        }

        for fila in letras.iter_mut() {
            for letra in fila.iter_mut() {
                if *letra == 0 {
                    *letra = b'A' + azar.rango(26) as u8;
                }
            }
        }
        Some(Tablero {
            letras,
            ubicaciones,
        })
    }

    /// Representación en texto para la consola del servidor.
    pub fn a_texto(&self) -> String {
        let mut s = String::new();
        for fila in &self.letras {
            for (i, l) in fila.iter().enumerate() {
                if i > 0 {
                    s.push(' ');
                }
                s.push(*l as char);
            }
            s.push('\n');
        }
        s
    }
}

/// Busca una palabra en el tablero (en las 8 direcciones).
/// Lo usan las pruebas automáticas para "jugar" sin interfaz.
pub fn buscar(letras: &Letras, palabra: &str) -> Option<Seleccion> {
    let n = palabra.len() as i32;
    for f in 0..TAM as i32 {
        for c in 0..TAM as i32 {
            for (df, dc) in DIRECCIONES {
                let (f1, c1) = (f + df * (n - 1), c + dc * (n - 1));
                if !(0..TAM as i32).contains(&f1) || !(0..TAM as i32).contains(&c1) {
                    continue;
                }
                let sel = Seleccion {
                    inicio: Celda::new(f as usize, c as usize),
                    fin: Celda::new(f1 as usize, c1 as usize),
                };
                if leer(letras, &sel).as_deref() == Some(palabra) {
                    return Some(sel);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn todas_las_palabras_quedan_en_el_tablero() {
        for semilla in 1..300 {
            let mut azar = Azar::con_semilla(semilla);
            let t = Tablero::generar(&PALABRAS, &mut azar).unwrap();
            assert_eq!(t.ubicaciones.len(), PALABRAS.len());
            for (palabra, sel) in &t.ubicaciones {
                assert_eq!(leer(&t.letras, sel).as_deref(), Some(palabra.as_str()));
            }
            assert!(t.letras.iter().flatten().all(|l| l.is_ascii_uppercase()));
        }
    }

    #[test]
    fn se_usan_las_ocho_direcciones() {
        let mut vistas = std::collections::HashSet::new();
        for semilla in 1..200 {
            let mut azar = Azar::con_semilla(semilla);
            let t = Tablero::generar(&PALABRAS, &mut azar).unwrap();
            for (_, s) in &t.ubicaciones {
                let df = (s.fin.fila as i32 - s.inicio.fila as i32).signum();
                let dc = (s.fin.col as i32 - s.inicio.col as i32).signum();
                vistas.insert((df, dc));
            }
        }
        assert_eq!(vistas.len(), 8);
    }

    #[test]
    fn seleccion_no_recta_se_rechaza() {
        let s = Seleccion {
            inicio: Celda::new(0, 0),
            fin: Celda::new(1, 3),
        };
        assert!(s.celdas().is_none());
        let s = Seleccion {
            inicio: Celda::new(0, 0),
            fin: Celda::new(3, 3),
        };
        assert_eq!(s.celdas().unwrap().len(), 4);
        let s = Seleccion {
            inicio: Celda::new(0, 0),
            fin: Celda::new(20, 0),
        };
        assert!(s.celdas().is_none());
    }

    #[test]
    fn ajuste_del_raton() {
        let c = Celda::new(7, 7);
        // Casi horizontal a la derecha.
        assert_eq!(
            ajustar_seleccion(c, Celda::new(8, 12)).fin,
            Celda::new(7, 12)
        );
        // Diagonal arriba-izquierda.
        assert_eq!(ajustar_seleccion(c, Celda::new(3, 2)).fin, Celda::new(2, 2));
        // Recorta al borde del tablero.
        let s = ajustar_seleccion(Celda::new(12, 12), Celda::new(14, 14));
        assert_eq!(s.fin, Celda::new(14, 14));
        let s = ajustar_seleccion(Celda::new(12, 3), Celda::new(14, 7));
        assert!(s.celdas().is_some());
    }
}
