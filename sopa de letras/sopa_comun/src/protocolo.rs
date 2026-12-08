//! Formato binario de los datagramas.
//!
//! Cada datagrama empieza con un byte que indica el tipo de mensaje; después
//! vienen los campos en un orden fijo. Los enteros van en orden de red
//! (big-endian), igual que `DataOutputStream` en Java. Las cadenas se escriben
//! como un `u16` con la longitud en bytes seguido del texto en UTF-8.
//!
//! | Tipo | Mensaje            | Sentido             |
//! |------|--------------------|---------------------|
//! | 1    | SolicitarPartida   | cliente → servidor  |
//! | 2    | Tablero            | servidor → cliente  |
//! | 3    | PalabraEncontrada  | cliente → servidor  |
//! | 4    | Validacion         | servidor → cliente  |
//! | 5    | FinJuego           | cliente → servidor  |
//! | 6    | Resultado          | servidor → cliente  |
//! | 7    | Error              | servidor → cliente  |

use crate::tablero::{Celda, Letras, Seleccion, TAM};

/// Tamaño del búfer de recepción. El mensaje más grande (el tablero) ocupa
/// unos 330 bytes, así que siempre cabe en un solo datagrama.
pub const TAM_BUFFER: usize = 2048;

const T_SOLICITAR: u8 = 1;
const T_TABLERO: u8 = 2;
const T_PALABRA: u8 = 3;
const T_VALIDACION: u8 = 4;
const T_FIN: u8 = 5;
const T_RESULTADO: u8 = 6;
const T_ERROR: u8 = 7;

/// Resultado de validar una palabra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Veredicto {
    Incorrecta = 0,
    Correcta = 1,
    Repetida = 2,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mensaje {
    /// `solicitud` es un número aleatorio del cliente: si el datagrama se
    /// reenvía, el servidor reconoce que es la misma petición.
    SolicitarPartida {
        solicitud: u32,
        nombre: String,
    },
    Tablero {
        solicitud: u32,
        partida: u32,
        letras: Letras,
        palabras: Vec<String>,
    },
    /// `secuencia` numera las palabras enviadas para detectar duplicados.
    PalabraEncontrada {
        partida: u32,
        secuencia: u16,
        seleccion: Seleccion,
    },
    Validacion {
        partida: u32,
        secuencia: u16,
        veredicto: Veredicto,
        palabra: String,
        seleccion: Seleccion,
        encontradas: u8,
        total: u8,
    },
    FinJuego {
        partida: u32,
        tiempo_ms: u64,
    },
    Resultado {
        partida: u32,
        tiempo_ms: u64,
        tiempo_servidor_ms: u64,
    },
    Error {
        mensaje: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum ErrorProtocolo {
    Vacio,
    TipoDesconocido(u8),
    Incompleto,
    TextoInvalido,
    ValorInvalido,
}

impl std::fmt::Display for ErrorProtocolo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ErrorProtocolo::Vacio => write!(f, "datagrama vacío"),
            ErrorProtocolo::TipoDesconocido(t) => write!(f, "tipo de mensaje desconocido ({t})"),
            ErrorProtocolo::Incompleto => write!(f, "datagrama incompleto"),
            ErrorProtocolo::TextoInvalido => write!(f, "texto no es UTF-8 válido"),
            ErrorProtocolo::ValorInvalido => write!(f, "valor fuera de rango"),
        }
    }
}

impl Mensaje {
    /// Serializa el mensaje en los bytes que viajan dentro del datagrama.
    pub fn codificar(&self) -> Vec<u8> {
        let mut e = Escritor(Vec::with_capacity(64));
        match self {
            Mensaje::SolicitarPartida { solicitud, nombre } => {
                e.u8(T_SOLICITAR);
                e.u32(*solicitud);
                e.texto(nombre);
            }
            Mensaje::Tablero {
                solicitud,
                partida,
                letras,
                palabras,
            } => {
                e.u8(T_TABLERO);
                e.u32(*solicitud);
                e.u32(*partida);
                e.u8(TAM as u8);
                e.u8(TAM as u8);
                for fila in letras {
                    e.0.extend_from_slice(fila);
                }
                e.u8(palabras.len() as u8);
                for p in palabras {
                    e.texto(p);
                }
            }
            Mensaje::PalabraEncontrada {
                partida,
                secuencia,
                seleccion,
            } => {
                e.u8(T_PALABRA);
                e.u32(*partida);
                e.u16(*secuencia);
                e.seleccion(seleccion);
            }
            Mensaje::Validacion {
                partida,
                secuencia,
                veredicto,
                palabra,
                seleccion,
                encontradas,
                total,
            } => {
                e.u8(T_VALIDACION);
                e.u32(*partida);
                e.u16(*secuencia);
                e.u8(*veredicto as u8);
                e.texto(palabra);
                e.seleccion(seleccion);
                e.u8(*encontradas);
                e.u8(*total);
            }
            Mensaje::FinJuego { partida, tiempo_ms } => {
                e.u8(T_FIN);
                e.u32(*partida);
                e.u64(*tiempo_ms);
            }
            Mensaje::Resultado {
                partida,
                tiempo_ms,
                tiempo_servidor_ms,
            } => {
                e.u8(T_RESULTADO);
                e.u32(*partida);
                e.u64(*tiempo_ms);
                e.u64(*tiempo_servidor_ms);
            }
            Mensaje::Error { mensaje } => {
                e.u8(T_ERROR);
                e.texto(mensaje);
            }
        }
        e.0
    }

    /// Lee un mensaje a partir de los bytes recibidos. Se lee en el mismo
    /// orden en que se escribió: ese orden es el contrato del protocolo.
    pub fn decodificar(datos: &[u8]) -> Result<Mensaje, ErrorProtocolo> {
        let mut l = Lector { datos, pos: 0 };
        let tipo = l.u8().map_err(|_| ErrorProtocolo::Vacio)?;
        let m = match tipo {
            T_SOLICITAR => Mensaje::SolicitarPartida {
                solicitud: l.u32()?,
                nombre: l.texto()?,
            },
            T_TABLERO => {
                let solicitud = l.u32()?;
                let partida = l.u32()?;
                let (filas, cols) = (l.u8()? as usize, l.u8()? as usize);
                if filas != TAM || cols != TAM {
                    return Err(ErrorProtocolo::ValorInvalido);
                }
                let mut letras: Letras = [[0; TAM]; TAM];
                for fila in letras.iter_mut() {
                    fila.copy_from_slice(l.bytes(TAM)?);
                }
                let n = l.u8()?;
                let mut palabras = Vec::with_capacity(n as usize);
                for _ in 0..n {
                    palabras.push(l.texto()?);
                }
                Mensaje::Tablero {
                    solicitud,
                    partida,
                    letras,
                    palabras,
                }
            }
            T_PALABRA => Mensaje::PalabraEncontrada {
                partida: l.u32()?,
                secuencia: l.u16()?,
                seleccion: l.seleccion()?,
            },
            T_VALIDACION => Mensaje::Validacion {
                partida: l.u32()?,
                secuencia: l.u16()?,
                veredicto: match l.u8()? {
                    0 => Veredicto::Incorrecta,
                    1 => Veredicto::Correcta,
                    2 => Veredicto::Repetida,
                    _ => return Err(ErrorProtocolo::ValorInvalido),
                },
                palabra: l.texto()?,
                seleccion: l.seleccion()?,
                encontradas: l.u8()?,
                total: l.u8()?,
            },
            T_FIN => Mensaje::FinJuego {
                partida: l.u32()?,
                tiempo_ms: l.u64()?,
            },
            T_RESULTADO => Mensaje::Resultado {
                partida: l.u32()?,
                tiempo_ms: l.u64()?,
                tiempo_servidor_ms: l.u64()?,
            },
            T_ERROR => Mensaje::Error {
                mensaje: l.texto()?,
            },
            otro => return Err(ErrorProtocolo::TipoDesconocido(otro)),
        };
        Ok(m)
    }

    /// Nombre corto para los registros de la consola.
    pub fn nombre(&self) -> &'static str {
        match self {
            Mensaje::SolicitarPartida { .. } => "SOLICITAR_PARTIDA",
            Mensaje::Tablero { .. } => "TABLERO",
            Mensaje::PalabraEncontrada { .. } => "PALABRA_ENCONTRADA",
            Mensaje::Validacion { .. } => "VALIDACION",
            Mensaje::FinJuego { .. } => "FIN_JUEGO",
            Mensaje::Resultado { .. } => "RESULTADO",
            Mensaje::Error { .. } => "ERROR",
        }
    }
}

struct Escritor(Vec<u8>);

impl Escritor {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn texto(&mut self, s: &str) {
        // Se recorta a 255 bytes sin partir un carácter UTF-8.
        let mut fin = s.len().min(255);
        while !s.is_char_boundary(fin) {
            fin -= 1;
        }
        self.u16(fin as u16);
        self.0.extend_from_slice(&s.as_bytes()[..fin]);
    }
    fn seleccion(&mut self, s: &Seleccion) {
        self.0
            .extend_from_slice(&[s.inicio.fila, s.inicio.col, s.fin.fila, s.fin.col]);
    }
}

struct Lector<'a> {
    datos: &'a [u8],
    pos: usize,
}

impl<'a> Lector<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], ErrorProtocolo> {
        let fin = self.pos.checked_add(n).ok_or(ErrorProtocolo::Incompleto)?;
        let s = self
            .datos
            .get(self.pos..fin)
            .ok_or(ErrorProtocolo::Incompleto)?;
        self.pos = fin;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, ErrorProtocolo> {
        Ok(self.bytes(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, ErrorProtocolo> {
        Ok(u16::from_be_bytes(self.bytes(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, ErrorProtocolo> {
        Ok(u32::from_be_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, ErrorProtocolo> {
        Ok(u64::from_be_bytes(self.bytes(8)?.try_into().unwrap()))
    }
    fn texto(&mut self) -> Result<String, ErrorProtocolo> {
        let n = self.u16()? as usize;
        let b = self.bytes(n)?;
        String::from_utf8(b.to_vec()).map_err(|_| ErrorProtocolo::TextoInvalido)
    }
    fn seleccion(&mut self) -> Result<Seleccion, ErrorProtocolo> {
        let b = self.bytes(4)?;
        Ok(Seleccion {
            inicio: Celda {
                fila: b[0],
                col: b[1],
            },
            fin: Celda {
                fila: b[2],
                col: b[3],
            },
        })
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn ida_y_vuelta(m: Mensaje) {
        let bytes = m.codificar();
        assert!(bytes.len() <= TAM_BUFFER);
        assert_eq!(Mensaje::decodificar(&bytes).unwrap(), m);
    }

    #[test]
    fn todos_los_mensajes_se_codifican_y_decodifican() {
        let sel = Seleccion {
            inicio: Celda::new(1, 2),
            fin: Celda::new(1, 8),
        };
        let mut letras = [[b'A'; TAM]; TAM];
        letras[3][4] = b'Z';
        ida_y_vuelta(Mensaje::SolicitarPartida {
            solicitud: 77,
            nombre: "Ana Peña".into(),
        });
        ida_y_vuelta(Mensaje::Tablero {
            solicitud: 77,
            partida: 3,
            letras,
            palabras: vec!["SOCKET".into(), "PUERTO".into()],
        });
        ida_y_vuelta(Mensaje::PalabraEncontrada {
            partida: 3,
            secuencia: 9,
            seleccion: sel,
        });
        ida_y_vuelta(Mensaje::Validacion {
            partida: 3,
            secuencia: 9,
            veredicto: Veredicto::Repetida,
            palabra: "SOCKET".into(),
            seleccion: sel,
            encontradas: 4,
            total: 10,
        });
        ida_y_vuelta(Mensaje::FinJuego {
            partida: 3,
            tiempo_ms: 83_456,
        });
        ida_y_vuelta(Mensaje::Resultado {
            partida: 3,
            tiempo_ms: 83_456,
            tiempo_servidor_ms: 83_500,
        });
        ida_y_vuelta(Mensaje::Error {
            mensaje: "algo falló".into(),
        });
    }

    #[test]
    fn datagramas_malformados_no_truenan() {
        assert_eq!(Mensaje::decodificar(&[]), Err(ErrorProtocolo::Vacio));
        assert_eq!(
            Mensaje::decodificar(&[99]),
            Err(ErrorProtocolo::TipoDesconocido(99))
        );
        assert_eq!(
            Mensaje::decodificar(&[T_FIN, 0, 0]),
            Err(ErrorProtocolo::Incompleto)
        );
        assert_eq!(
            Mensaje::decodificar(b"HOLA"),
            Err(ErrorProtocolo::TipoDesconocido(b'H'))
        );
        let bytes = Mensaje::SolicitarPartida {
            solicitud: 1,
            nombre: "x".repeat(10),
        }
        .codificar();
        for corte in 0..bytes.len() {
            assert!(Mensaje::decodificar(&bytes[..corte]).is_err());
        }
    }

    #[test]
    fn el_tablero_cabe_en_un_datagrama() {
        let palabras = crate::tablero::PALABRAS
            .iter()
            .map(|s| s.to_string())
            .collect();
        let m = Mensaje::Tablero {
            solicitud: 1,
            partida: 1,
            letras: [[b'A'; TAM]; TAM],
            palabras,
        };
        assert!(m.codificar().len() < 512);
    }
}
