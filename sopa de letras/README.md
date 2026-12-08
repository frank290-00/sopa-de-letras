# Sopa de letras con sockets de datagrama e hilos

Práctica final de Redes · **5CV50 · Equipo 1** · Prof. Ricardo Hernández Cerón

Juego de sopa de letras cliente/servidor sobre **UDP** escrito en **Rust**.
El servidor atiende cada partida en su **propio hilo**; el cliente es una
aplicación gráfica hecha con **egui** y dibujada por la **GPU** (wgpu).

Las palabras son del tema de la exposición del equipo (Redes y conectividad):
SOCKET, DATAGRAMA, HANDSHAKE, PUERTO, SERVIDOR, CLIENTE, PAQUETE, PROTOCOLO,
ENDIANNESS y CONCURRENTE.

## Requisitos

- Rust (instalado con [rustup](https://rustup.rs)). En Windows, rustup pide las
  herramientas de compilación de Visual Studio (C++ build tools).
- La primera compilación descarga egui/wgpu de crates.io: necesita internet.

## Ejecución rápida (Windows)

Doble clic en `ejecutar.bat`, o desde una terminal:

```bat
ejecutar.bat          :: puerto 5000
ejecutar.bat 6000     :: otro puerto
```

Compila, abre el servidor en una ventana de consola y luego el cliente.

## Ejecución manual

```bash
cargo build --release

# Terminal 1: servidor  (servidor [puerto] [archivo_de_tiempos])
target/release/servidor 5000

# Terminal 2 (o varias): cliente
target/release/cliente
```

En el cliente: escribe la IP y el puerto del servidor y tu nombre, presiona
**Comenzar partida** y **arrastra** con el ratón sobre las letras para marcar
una palabra (al derecho, al revés, vertical, horizontal o diagonal).

Para jugar desde otra computadora de la red, usa la IP de la máquina del
servidor y permite el puerto UDP en su firewall.

## Cómo cumple la práctica

| Lo que pide la práctica | Dónde está |
|---|---|
| Botón que crea un socket de datagrama y se comunica con el servidor (puerto elegido por el usuario) | `cliente/src/main.rs` → `comenzar()`; `sopa_comun/src/red_cliente.rs` → `iniciar_partida()` (`UdpSocket::bind("0.0.0.0:0")`) |
| Servidor genera tablero 15×15 con palabras al azar (horizontal, vertical, diagonal) y relleno aleatorio | `sopa_comun/src/tablero.rs` → `Tablero::generar()` (8 direcciones) |
| Cada palabra encontrada se envía al servidor para validarla y se marca con otro color | Mensajes `PALABRA_ENCONTRADA` / `VALIDACION`; cada palabra tiene su color |
| Al terminar, el servidor recibe del cliente el tiempo | Mensaje `FIN_JUEGO` |
| El servidor responde con el tiempo y guarda nombre y tiempo en un archivo | Mensaje `RESULTADO`; `tiempos.txt` |
| Se imprime en pantalla el tiempo empleado | Pantalla «¡COMPLETADO!» del cliente y consola del servidor |
| Hilos para atender a cada cliente | `servidor/src/lib.rs`: hilo receptor + un hilo `partida-N` por cliente |

## Protocolo

Cada datagrama empieza con un byte de tipo; los enteros van en orden de red
(big-endian) y las cadenas como longitud `u16` + UTF-8.

| Tipo | Mensaje | Sentido | Campos |
|---|---|---|---|
| 1 | SOLICITAR_PARTIDA | C → S | solicitud u32, nombre |
| 2 | TABLERO | S → C | solicitud u32, partida u32, filas u8, columnas u8, 225 letras, n u8, n palabras |
| 3 | PALABRA_ENCONTRADA | C → S | partida u32, secuencia u16, fila/col inicio, fila/col fin |
| 4 | VALIDACION | S → C | partida, secuencia, veredicto u8, palabra, selección, encontradas u8, total u8 |
| 5 | FIN_JUEGO | C → S | partida u32, tiempo_ms u64 |
| 6 | RESULTADO | S → C | partida u32, tiempo_ms u64, tiempo_servidor_ms u64 |
| 7 | ERROR | S → C | mensaje |

El tablero completo ocupa 339 bytes: cabe en un solo datagrama.

**Pérdida de datagramas.** UDP no garantiza la entrega. El cliente reenvía cada
petición si no hay respuesta en 0.7 s (hasta 5 intentos). El servidor reconoce
los reenvíos por el número de *solicitud* o de *secuencia* y repite la misma
respuesta, así que una palabra nunca se cuenta dos veces y el tiempo se
registra una sola vez.

## Hilos del servidor

```
                      ┌──────────────► hilo partida-1 ──┐
 datagramas ──► hilo  │  (canal mpsc)                   │ send_to()
 (puerto UDP)  receptor ─────────────► hilo partida-2 ──┼──────────► clientes
                      │                                 │
                      └──────────────► hilo partida-N ──┘
```

- El **receptor** es el único que llama a `recv_from`; decodifica y reparte cada
  datagrama al hilo de su partida por un canal.
- Cada **hilo de partida** genera su tablero, valida las palabras, envía las
  respuestas por el socket compartido (`Arc<UdpSocket>`) y registra el tiempo.
- `tiempos.txt` está protegido con un `Mutex`.

El cliente también usa un hilo: la ventana nunca toca el socket, le manda
comandos a un hilo de red por un canal para no congelarse mientras espera.

## Estructura

```
sopa_comun/   protocolo, tablero, generador aleatorio, hilo de red del cliente
servidor/     servidor UDP (src/lib.rs) y pruebas de extremo a extremo (tests/)
cliente/      aplicación gráfica (egui + wgpu)
ejecutar.bat  compilar y abrir servidor + cliente
```

## Pruebas

```bash
cargo test -p sopa_comun -p servidor
```

Incluyen: partida completa, 5 clientes simultáneos, un proxy que tira 1 de cada
3 datagramas, servidor apagado y datagramas basura.

## Problemas frecuentes

- **«Address already in use»** al abrir el servidor: ya hay otro escuchando en
  ese puerto. Ciérralo o usa otro puerto.
- **«El servidor no respondió»**: el servidor no está abierto, el puerto no
  coincide o el firewall bloquea UDP (en Windows, permite el acceso la primera
  vez que se abre `servidor.exe`).
- **La ventana no abre / error de wgpu**: actualiza el controlador de video. Si
  la tarjeta es muy vieja, cambia `eframe::Renderer::Wgpu` por
  `eframe::Renderer::Glow` en `cliente/src/main.rs`.
