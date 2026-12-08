//! Cliente gráfico de la Sopa de letras.
//!
//! La ventana se dibuja con egui sobre wgpu (GPU). Toda la comunicación UDP
//! ocurre en un hilo aparte (`sopa_comun::red_cliente`), así la interfaz no
//! se congela mientras espera al servidor.

// En la versión release no se abre la consola negra junto a la ventana.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, Vec2,
};
use sopa_comun::formatear_tiempo;
use sopa_comun::protocolo::Veredicto;
use sopa_comun::red_cliente::{iniciar_hilo, Comando, Evento, Reintentos};
use sopa_comun::tablero::{ajustar_seleccion, Celda, Letras, Seleccion, TAM};

// ── Paleta ───────────────────────────────────────────────────────────────
const FONDO: Color32 = Color32::from_rgb(15, 17, 26);
const PANEL: Color32 = Color32::from_rgb(22, 25, 37);
const TABLERO: Color32 = Color32::from_rgb(28, 32, 48);
const CELDA: Color32 = Color32::from_rgb(36, 41, 61);
const CELDA_HOVER: Color32 = Color32::from_rgb(52, 59, 88);
const LETRA: Color32 = Color32::from_rgb(214, 220, 240);
const TENUE: Color32 = Color32::from_rgb(130, 138, 165);
const ACENTO: Color32 = Color32::from_rgb(99, 179, 255);
const EXITO: Color32 = Color32::from_rgb(92, 214, 140);
const ERROR: Color32 = Color32::from_rgb(255, 99, 112);

/// Un color distinto para cada palabra encontrada.
const COLORES: [Color32; 10] = [
    Color32::from_rgb(255, 107, 129),
    Color32::from_rgb(255, 165, 82),
    Color32::from_rgb(250, 211, 72),
    Color32::from_rgb(120, 220, 120),
    Color32::from_rgb(64, 210, 200),
    Color32::from_rgb(90, 170, 255),
    Color32::from_rgb(150, 130, 255),
    Color32::from_rgb(220, 120, 240),
    Color32::from_rgb(255, 140, 200),
    Color32::from_rgb(180, 200, 90),
];

fn main() -> eframe::Result {
    let opciones = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Sopa de letras · Redes 5CV50 · Equipo 1")
            .with_inner_size([1080.0, 760.0])
            .with_min_inner_size([860.0, 620.0]),
        // Render nativo por GPU.
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "sopa-de-letras",
        opciones,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}

struct Encontrada {
    seleccion: Seleccion,
    color: Color32,
}

struct Juego {
    partida: u32,
    letras: Letras,
    palabras: Vec<String>,
    encontradas: Vec<Option<Encontrada>>,
    inicio: Instant,
    /// Tiempo final (se congela el cronómetro al encontrar la última palabra).
    fin: Option<Duration>,
    /// Tiempos confirmados por el servidor: (cliente, servidor) en ms.
    resultado: Option<(u64, u64)>,
    /// Selección en curso con el ratón: (celda inicial, celda actual).
    arrastre: Option<(Celda, Celda)>,
    /// Selecciones enviadas que esperan validación.
    pendientes: Vec<Seleccion>,
    /// Selección rechazada, para hacerla parpadear en rojo.
    rechazo: Option<(Seleccion, Instant)>,
    red: String,
}

impl Juego {
    fn transcurrido(&self) -> Duration {
        self.fin.unwrap_or_else(|| self.inicio.elapsed())
    }
    fn cuantas(&self) -> usize {
        self.encontradas.iter().filter(|e| e.is_some()).count()
    }
}

struct App {
    servidor: String,
    puerto: String,
    nombre: String,
    tx: Sender<Comando>,
    rx: Receiver<Evento>,
    juego: Option<Juego>,
    conectando: bool,
    aviso: Option<(String, Color32)>,
    bitacora: VecDeque<String>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut v = egui::Visuals::dark();
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = Color32::from_rgb(12, 14, 22);
        v.selection.bg_fill = ACENTO.gamma_multiply(0.5);
        cc.egui_ctx.set_visuals(v);

        // El hilo de red avisa a la ventana para que se redibuje al llegar algo.
        let ctx = cc.egui_ctx.clone();
        let (tx, rx) = iniciar_hilo(Reintentos::default(), move || ctx.request_repaint());

        App {
            servidor: "127.0.0.1".into(),
            puerto: "5000".into(),
            nombre: "Equipo 1".into(),
            tx,
            rx,
            juego: None,
            conectando: false,
            aviso: None,
            bitacora: VecDeque::new(),
        }
    }

    fn anotar(&mut self, texto: String) {
        self.bitacora.push_front(texto);
        self.bitacora.truncate(8);
    }

    fn comenzar(&mut self) {
        let puerto = match self.puerto.trim().parse::<u16>() {
            Ok(p) if p > 0 => p,
            _ => {
                self.aviso = Some(("El puerto debe ser un número entre 1 y 65535".into(), ERROR));
                return;
            }
        };
        self.juego = None;
        self.conectando = true;
        self.aviso = Some((
            format!("Conectando con {}:{puerto}…", self.servidor.trim()),
            TENUE,
        ));
        self.anotar(">> SOLICITAR_PARTIDA".into());
        let _ = self.tx.send(Comando::Iniciar {
            servidor: self.servidor.clone(),
            puerto,
            nombre: self.nombre.clone(),
        });
    }

    fn procesar_eventos(&mut self) {
        while let Ok(evento) = self.rx.try_recv() {
            match evento {
                Evento::Tablero {
                    partida,
                    letras,
                    palabras,
                    servidor,
                    local,
                } => {
                    self.conectando = false;
                    self.anotar(format!("<< TABLERO (partida {partida})"));
                    self.aviso = Some((
                        "¡A jugar! Arrastra sobre las letras para marcar una palabra.".into(),
                        ACENTO,
                    ));
                    let n = palabras.len();
                    self.juego = Some(Juego {
                        partida,
                        letras,
                        palabras,
                        encontradas: (0..n).map(|_| None).collect(),
                        inicio: Instant::now(),
                        fin: None,
                        resultado: None,
                        arrastre: None,
                        pendientes: Vec::new(),
                        rechazo: None,
                        red: format!("Cliente :{} → servidor {servidor}", local.port()),
                    });
                }
                Evento::Validacion {
                    veredicto,
                    palabra,
                    seleccion,
                    encontradas,
                    total,
                } => {
                    self.anotar(format!("<< VALIDACION {veredicto:?}"));
                    let Some(j) = self.juego.as_mut() else {
                        continue;
                    };
                    j.pendientes.retain(|s| *s != seleccion);
                    match veredicto {
                        Veredicto::Correcta => {
                            if let Some(i) = j.palabras.iter().position(|p| *p == palabra) {
                                j.encontradas[i] = Some(Encontrada {
                                    seleccion,
                                    color: COLORES[i % COLORES.len()],
                                });
                            }
                            self.aviso =
                                Some((format!("¡{palabra}! ({encontradas}/{total})"), EXITO));
                            if j.fin.is_none() && j.cuantas() == j.palabras.len() {
                                let tiempo = j.inicio.elapsed();
                                j.fin = Some(tiempo);
                                let _ = self.tx.send(Comando::Terminar {
                                    tiempo_ms: tiempo.as_millis() as u64,
                                });
                                self.anotar(">> FIN_JUEGO".into());
                                self.aviso = Some((
                                    "¡Encontraste todas! Enviando tu tiempo al servidor…".into(),
                                    EXITO,
                                ));
                            }
                        }
                        Veredicto::Repetida => {
                            self.aviso =
                                Some((format!("{palabra} ya la habías encontrado"), TENUE));
                        }
                        Veredicto::Incorrecta => {
                            j.rechazo = Some((seleccion, Instant::now()));
                            self.aviso = Some(("Esa no es una de las palabras".into(), ERROR));
                        }
                    }
                }
                Evento::Resultado {
                    tiempo_ms,
                    tiempo_servidor_ms,
                } => {
                    self.anotar("<< RESULTADO".into());
                    if let Some(j) = self.juego.as_mut() {
                        j.resultado = Some((tiempo_ms, tiempo_servidor_ms));
                    }
                    self.aviso = Some((
                        format!(
                            "Tiempo registrado en el servidor: {}",
                            formatear_tiempo(tiempo_ms)
                        ),
                        EXITO,
                    ));
                }
                Evento::Error(e) => {
                    self.conectando = false;
                    self.anotar("<< ERROR".into());
                    if let Some(j) = self.juego.as_mut() {
                        j.pendientes.clear();
                    }
                    self.aviso = Some((e, ERROR));
                }
            }
        }
    }

    fn barra_superior(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("barra")
            .frame(egui::Frame::default().fill(PANEL).inner_margin(14.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SOPA DE LETRAS")
                            .size(24.0)
                            .strong()
                            .color(ACENTO),
                    );
                    ui.add_space(16.0);
                    ui.label(RichText::new("Servidor").color(TENUE));
                    ui.add(egui::TextEdit::singleline(&mut self.servidor).desired_width(130.0));
                    ui.label(RichText::new("Puerto").color(TENUE));
                    ui.add(egui::TextEdit::singleline(&mut self.puerto).desired_width(60.0));
                    ui.label(RichText::new("Jugador").color(TENUE));
                    ui.add(egui::TextEdit::singleline(&mut self.nombre).desired_width(140.0));
                    ui.add_space(10.0);

                    let texto = if self.conectando {
                        "Conectando…"
                    } else if self.juego.is_some() {
                        "Nueva partida"
                    } else {
                        "Comenzar partida"
                    };
                    let boton =
                        egui::Button::new(RichText::new(texto).size(16.0).strong().color(FONDO))
                            .fill(ACENTO)
                            .min_size(Vec2::new(170.0, 34.0));
                    if ui.add_enabled(!self.conectando, boton).clicked() {
                        self.comenzar();
                    }
                });
            });
    }

    fn panel_lateral(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("lateral")
            .exact_width(300.0)
            .resizable(false)
            .frame(egui::Frame::default().fill(PANEL).inner_margin(18.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(RichText::new("TIEMPO").size(13.0).color(TENUE));
                    let (tiempo, color) = match &self.juego {
                        Some(j) if j.fin.is_some() => {
                            (formatear_tiempo(j.transcurrido().as_millis() as u64), EXITO)
                        }
                        Some(j) => (formatear_tiempo(j.transcurrido().as_millis() as u64), LETRA),
                        None => ("00:00.000".into(), TENUE),
                    };
                    ui.label(RichText::new(tiempo).size(42.0).monospace().color(color));
                    ui.add_space(10.0);

                    if let Some(j) = &self.juego {
                        let (n, total) = (j.cuantas(), j.palabras.len());
                        ui.add(
                            egui::ProgressBar::new(n as f32 / total.max(1) as f32)
                                .text(format!("{n} de {total} palabras")),
                        );
                        ui.add_space(12.0);
                        ui.label(RichText::new("PALABRAS").size(13.0).color(TENUE));
                        ui.add_space(4.0);
                        for (i, p) in j.palabras.iter().enumerate() {
                            let texto = match &j.encontradas[i] {
                                Some(e) => RichText::new(format!("✔  {p}"))
                                    .strikethrough()
                                    .color(e.color),
                                None => RichText::new(format!("•  {p}")).color(LETRA),
                            };
                            ui.label(texto.size(17.0).monospace());
                        }
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new(format!("Partida {} · {}", j.partida, j.red))
                                .size(12.0)
                                .color(TENUE),
                        );
                    } else {
                        ui.label(
                            RichText::new(
                                "Presiona «Comenzar partida» para pedir un tablero al servidor.",
                            )
                            .color(TENUE),
                        );
                    }

                    if let Some((texto, color)) = &self.aviso {
                        ui.add_space(14.0);
                        ui.label(RichText::new(texto).size(15.0).color(*color));
                    }

                    if !self.bitacora.is_empty() {
                        ui.add_space(18.0);
                        ui.label(RichText::new("DATAGRAMAS").size(13.0).color(TENUE));
                        for linea in &self.bitacora {
                            ui.label(RichText::new(linea).size(12.0).monospace().color(TENUE));
                        }
                    }
                });
            });
    }

    fn area_central(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(FONDO).inner_margin(24.0))
            .show(ctx, |ui| match self.juego.as_mut() {
                Some(juego) => {
                    if let Some(sel) = dibujar_tablero(ui, juego) {
                        juego.pendientes.push(sel);
                        let _ = self.tx.send(Comando::Palabra(sel));
                        self.bitacora.push_front(">> PALABRA_ENCONTRADA".into());
                        self.bitacora.truncate(8);
                    }
                }
                None => {
                    ui.vertical_centered(|ui| {
                        ui.add_space(ui.available_height() * 0.35);
                        let texto = if self.conectando { "Esperando el tablero del servidor…" } else { "Sin partida" };
                        ui.label(RichText::new(texto).size(26.0).color(LETRA));
                        ui.label(
                            RichText::new("Escribe la IP y el puerto del servidor y presiona «Comenzar partida».")
                                .size(15.0)
                                .color(TENUE),
                        );
                    });
                }
            });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.procesar_eventos();
        self.barra_superior(ctx);
        self.panel_lateral(ctx);
        self.area_central(ctx);

        // Mientras corre el cronómetro (o hay animación), redibujar ~30 veces por segundo.
        if let Some(j) = &self.juego {
            if j.fin.is_none() || j.rechazo.is_some() {
                ctx.request_repaint_after(Duration::from_millis(33));
            }
        }
    }
}

/// Dibuja el tablero y procesa el arrastre del ratón.
/// Devuelve la selección que el usuario acaba de soltar, si hay una.
fn dibujar_tablero(ui: &mut egui::Ui, j: &mut Juego) -> Option<Seleccion> {
    let disponible = ui.available_rect_before_wrap();
    let lado = disponible.width().min(disponible.height()).max(240.0);
    let rect = Rect::from_center_size(disponible.center(), Vec2::splat(lado));
    let respuesta = ui.allocate_rect(rect, Sense::drag());
    let pintor = ui.painter_at(rect.expand(12.0));
    let celda = lado / TAM as f32;

    let centro = |c: Celda| {
        rect.min + Vec2::new((c.col as f32 + 0.5) * celda, (c.fila as f32 + 0.5) * celda)
    };
    let celda_en = |p: Pos2| {
        let r = p - rect.min;
        let col = (r.x / celda).floor().clamp(0.0, TAM as f32 - 1.0) as usize;
        let fila = (r.y / celda).floor().clamp(0.0, TAM as f32 - 1.0) as usize;
        Celda::new(fila, col)
    };

    // ── Ratón ──
    let mut soltada = None;
    if j.fin.is_none() {
        if respuesta.drag_started() {
            if let Some(origen) = ui.input(|i| i.pointer.press_origin()) {
                if rect.contains(origen) {
                    let c = celda_en(origen);
                    j.arrastre = Some((c, c));
                }
            }
        }
        if respuesta.dragged() {
            if let (Some((ini, _)), Some(p)) = (j.arrastre, respuesta.interact_pointer_pos()) {
                j.arrastre = Some((ini, celda_en(p)));
            }
        }
        if respuesta.drag_stopped() {
            if let Some((ini, act)) = j.arrastre.take() {
                let sel = ajustar_seleccion(ini, act);
                if sel.inicio != sel.fin {
                    soltada = Some(sel);
                }
            }
        }
    } else {
        j.arrastre = None;
    }

    // ── Fondo y celdas ──
    pintor.rect_filled(rect.expand(10.0), 16.0, TABLERO);
    let hover = respuesta
        .hover_pos()
        .filter(|p| rect.contains(*p))
        .map(celda_en);
    for f in 0..TAM {
        for c in 0..TAM {
            let r = Rect::from_min_size(
                rect.min + Vec2::new(c as f32 * celda, f as f32 * celda),
                Vec2::splat(celda),
            )
            .shrink(celda * 0.06);
            let color = if hover == Some(Celda::new(f, c)) && j.fin.is_none() {
                CELDA_HOVER
            } else {
                CELDA
            };
            pintor.rect_filled(r, celda * 0.18, color);
        }
    }

    // ── Marcas ──
    let ancho = celda * 0.78;
    let mut cubiertas = [[false; TAM]; TAM];
    for e in j.encontradas.iter().flatten() {
        capsula(
            &pintor,
            centro(e.seleccion.inicio),
            centro(e.seleccion.fin),
            ancho,
            e.color.gamma_multiply(0.75),
        );
        for c in e.seleccion.celdas().unwrap_or_default() {
            cubiertas[c.fila as usize][c.col as usize] = true;
        }
    }
    for s in &j.pendientes {
        capsula(
            &pintor,
            centro(s.inicio),
            centro(s.fin),
            ancho,
            Color32::from_white_alpha(40),
        );
    }
    if let Some((s, cuando)) = j.rechazo {
        let t = cuando.elapsed().as_secs_f32();
        if t < 0.7 {
            let alfa = 1.0 - t / 0.7;
            capsula(
                &pintor,
                centro(s.inicio),
                centro(s.fin),
                ancho,
                ERROR.gamma_multiply(0.7 * alfa),
            );
        } else {
            j.rechazo = None;
        }
    }
    if let Some((ini, act)) = j.arrastre {
        let s = ajustar_seleccion(ini, act);
        capsula(
            &pintor,
            centro(s.inicio),
            centro(s.fin),
            ancho,
            ACENTO.gamma_multiply(0.55),
        );
    }

    // ── Letras ──
    let fuente = FontId::monospace(celda * 0.5);
    for f in 0..TAM {
        for c in 0..TAM {
            let color = if cubiertas[f][c] {
                Color32::WHITE
            } else {
                LETRA
            };
            pintor.text(
                centro(Celda::new(f, c)),
                Align2::CENTER_CENTER,
                (j.letras[f][c] as char).to_string(),
                fuente.clone(),
                color,
            );
        }
    }

    // ── Pantalla final ──
    if let Some(fin) = j.fin {
        pintor.rect_filled(rect.expand(10.0), 16.0, Color32::from_black_alpha(165));
        pintor.text(
            rect.center() - Vec2::new(0.0, celda * 1.4),
            Align2::CENTER_CENTER,
            "¡COMPLETADO!",
            FontId::proportional(celda * 1.3),
            EXITO,
        );
        pintor.text(
            rect.center() + Vec2::new(0.0, celda * 0.3),
            Align2::CENTER_CENTER,
            formatear_tiempo(fin.as_millis() as u64),
            FontId::monospace(celda * 1.1),
            Color32::WHITE,
        );
        let pie = match j.resultado {
            Some((_, servidor)) => format!(
                "Tiempo registrado en el servidor · medido por el servidor: {}",
                formatear_tiempo(servidor)
            ),
            None => "Enviando tu tiempo al servidor…".into(),
        };
        pintor.text(
            rect.center() + Vec2::new(0.0, celda * 1.7),
            Align2::CENTER_CENTER,
            pie,
            FontId::proportional(celda * 0.42),
            TENUE,
        );
    }

    soltada
}

/// Dibuja una "cápsula" (rectángulo con extremos redondos) de `a` a `b`,
/// como el marcatextos de una sopa de letras en papel.
fn capsula(pintor: &egui::Painter, a: Pos2, b: Pos2, ancho: f32, color: Color32) {
    let r = ancho / 2.0;
    let d = if (b - a).length() < 0.5 {
        Vec2::X
    } else {
        (b - a).normalized()
    };
    let n = d.rot90();
    const PASOS: usize = 12;
    let mut puntos = Vec::with_capacity(2 * (PASOS + 1));
    // Medio círculo alrededor de b (de -90° a +90° respecto a la dirección)...
    for k in 0..=PASOS {
        let t = -PI / 2.0 + PI * k as f32 / PASOS as f32;
        puntos.push(b + (d * t.cos() + n * t.sin()) * r);
    }
    // ...y medio círculo alrededor de a (de +90° a +270°).
    for k in 0..=PASOS {
        let t = PI / 2.0 + PI * k as f32 / PASOS as f32;
        puntos.push(a + (d * t.cos() + n * t.sin()) * r);
    }
    pintor.add(Shape::convex_polygon(puntos, color, Stroke::NONE));
}
