use crate::engine::{Engine, Line, Snapshot};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, Sense, Stroke,
    StrokeKind, TextFormat, Ui, Vec2,
};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const BG: Color32 = Color32::from_rgb(0, 0, 0);
const PANEL: Color32 = Color32::from_rgb(7, 7, 9);
const SURFACE: Color32 = Color32::from_rgb(14, 14, 17);
const SURFACE_HOVER: Color32 = Color32::from_rgb(23, 23, 27);
const LINE: Color32 = Color32::from_rgb(38, 38, 43);
const LINE_STRONG: Color32 = Color32::from_rgb(63, 63, 70);
const LINE_HOVER: Color32 = Color32::from_rgb(90, 90, 99);
const FG: Color32 = Color32::WHITE;
const MUTED: Color32 = Color32::from_rgb(154, 154, 163);
const DIM: Color32 = Color32::from_rgb(91, 91, 100);
const LOG_TEXT: Color32 = Color32::from_rgb(212, 212, 216);

fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

fn bold_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

fn tag_color(tag: &str) -> Color32 {
    match tag {
        "error" => Color32::from_rgb(248, 113, 113),
        "warn" => Color32::from_rgb(251, 191, 36),
        "action" => Color32::WHITE,
        "c-core" => Color32::from_rgb(163, 230, 53),
        "mtk" => Color32::from_rgb(125, 211, 252),
        "help" => Color32::from_rgb(196, 181, 253),
        "search" => Color32::from_rgb(147, 197, 253),
        _ => Color32::from_rgb(107, 107, 115),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Brom,
    Payload,
    Mtk,
    Tools,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Brom => "BROM",
            Tab::Payload => "Payload",
            Tab::Mtk => "mtkclient",
            Tab::Tools => "Утилиты",
        }
    }

    fn meta(self) -> (&'static str, &'static str) {
        match self {
            Tab::Brom => ("BROM И УСТРОЙСТВО", "VID 0e8d · BROM / preloader / DA"),
            Tab::Payload => ("PAYLOAD И DA", "поиск · загрузка · контрольные суммы"),
            Tab::Mtk => ("MTKCLIENT", "прямые команды через бэкенд"),
            Tab::Tools => ("УТИЛИТЫ", "служебные операции"),
        }
    }

    fn actions(self) -> Vec<Action> {
        match self {
            Tab::Brom => vec![
                ex("Поймать BROM", "brom", "brom"),
                ex("Статус ядра", "status", "status"),
                ex("Инфо устройства", "info", "info"),
                pr(
                    "Найти boot: точный...",
                    "точная модель",
                    Prompt::BootSearchPrecise,
                ),
                pr(
                    "Найти boot: общий...",
                    "шире, больше ссылок",
                    Prompt::BootSearchGeneral,
                ),
                ex("Антибутлуп: план", "vbmeta · сброс данных", "anti-bootloop"),
                prd(
                    "Антибутлуп: выполнить...",
                    "стереть данные",
                    Prompt::Bootloop,
                ),
                pr("Починить boot: план...", "stock boot.img", Prompt::BootPlan),
                prd(
                    "Починить boot: записать...",
                    "с резервной копией",
                    Prompt::BootFlash,
                ),
                ex("Таблица разделов", "mtk printgpt", "mtk printgpt"),
                ex("Проверка разблокировки", "unlock", "unlock"),
                ex("Сканировать USB", "brom", "brom"),
                ex(
                    "Конфиг таргета",
                    "mtk gettargetconfig",
                    "mtk gettargetconfig",
                ),
                ex("Запустить ядро", "start", "start"),
                dk("Сбросить состояние", "reset", "reset"),
            ],
            Tab::Payload => vec![
                ex("Найти payload", "payload find", "payload find"),
                pr("Найти в каталоге...", "payload find <dir>", Prompt::Dir),
                pr("Загрузить payload...", "payload load <file>", Prompt::File),
                ex("Инфо payload", "payload info", "payload info"),
                pr("CRC файла...", "payload load <file>", Prompt::File),
                dk("Очистить журнал", "clear", "clear"),
            ],
            Tab::Mtk => vec![
                ex("printgpt", "таблица разделов", "mtk printgpt"),
                ex(
                    "gettargetconfig",
                    "конфигурация таргета",
                    "mtk gettargetconfig",
                ),
                ex("dumpbrom", "дамп BROM", "mtk dumpbrom"),
                ex("printgpt --auth", "с авторизацией", "mtk printgpt --auth"),
                ex("reset", "перезагрузка устройства", "mtk reset"),
                dk("Справка mtkclient", "mtk без аргументов", "mtk"),
            ],
            Tab::Tools => vec![
                ex("Версия", "version", "version"),
                ex("Справка", "help", "help"),
                ex("Состояние", "status", "status"),
                ex("Запустить ядро", "start", "start"),
                ex("Очистить журнал", "clear", "clear"),
                ex("Экспорт журнала", "coreapp-log.txt", "export"),
                dk("Сброс", "reset", "reset"),
            ],
        }
    }
}

#[derive(Clone, Copy)]
enum Prompt {
    Dir,
    File,
    Bootloop,
    BootPlan,
    BootFlash,
    BootSearchPrecise,
    BootSearchGeneral,
}

#[derive(Clone)]
struct Action {
    title: &'static str,
    hint: &'static str,
    dark: bool,
    cmd: Option<&'static str>,
    prompt: Option<Prompt>,
}

fn ex(title: &'static str, hint: &'static str, cmd: &'static str) -> Action {
    Action {
        title,
        hint,
        dark: false,
        cmd: Some(cmd),
        prompt: None,
    }
}

fn pr(title: &'static str, hint: &'static str, prompt: Prompt) -> Action {
    Action {
        title,
        hint,
        dark: false,
        cmd: None,
        prompt: Some(prompt),
    }
}

fn dk(title: &'static str, hint: &'static str, cmd: &'static str) -> Action {
    Action {
        title,
        hint,
        dark: true,
        cmd: Some(cmd),
        prompt: None,
    }
}

fn prd(title: &'static str, hint: &'static str, prompt: Prompt) -> Action {
    Action {
        title,
        hint,
        dark: true,
        cmd: None,
        prompt: Some(prompt),
    }
}

struct PromptState {
    kind: Prompt,
    value: String,
    focus: bool,
}

pub fn run() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1560.0, 980.0])
            .with_min_inner_size([960.0, 640.0])
            .with_title("CoreApp // C+Rust"),
        ..Default::default()
    };
    eframe::run_native(
        "CoreApp // C+Rust",
        options,
        Box::new(|cc| Ok(Box::new(CoreApp::new(cc)))),
    )
}

struct CoreApp {
    snapshot: Snapshot,
    tab: Tab,
    cmd_input: String,
    mtk_input: String,
    prompt: Option<PromptState>,
    cmd_tx: mpsc::Sender<String>,
    snap_rx: mpsc::Receiver<Snapshot>,
    pending: bool,
    search_open: bool,
    last_search_id: u64,
}

impl CoreApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_fonts(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);

        let (cmd_tx, cmd_rx) = mpsc::channel::<String>();
        let (snap_tx, snap_rx) = mpsc::channel::<Snapshot>();

        thread::spawn(move || {
            let mut engine = Engine::new();
            let _ = snap_tx.send(engine.snapshot());
            loop {
                let timeout = if engine.is_watching() {
                    Duration::from_millis(120)
                } else {
                    Duration::from_secs(1)
                };
                match cmd_rx.recv_timeout(timeout) {
                    Ok(cmd) => {
                        let started = Instant::now();
                        engine.exec(&cmd);
                        let mut snap = engine.snapshot();
                        snap.latency_ms = started.elapsed().as_secs_f64() * 1000.0;
                        if snap_tx.send(snap).is_err() {
                            break;
                        }
                        if engine.capture_pending() {
                            engine.capture();
                            if snap_tx.send(engine.snapshot()).is_err() {
                                break;
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if engine.is_watching() && engine.tick() {
                            if snap_tx.send(engine.snapshot()).is_err() {
                                break;
                            }
                            if engine.capture_pending() {
                                engine.capture();
                                if snap_tx.send(engine.snapshot()).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        let mut snapshot = Snapshot::default();
        snapshot.log.push(Line {
            tag: "system".to_string(),
            text: "Инициализация ядра...".to_string(),
        });

        CoreApp {
            snapshot,
            tab: Tab::Brom,
            cmd_input: String::new(),
            mtk_input: String::new(),
            prompt: None,
            cmd_tx,
            snap_rx,
            pending: false,
            search_open: false,
            last_search_id: 0,
        }
    }

    fn send(&mut self, cmd: impl Into<String>) {
        if self.cmd_tx.send(cmd.into()).is_ok() {
            self.pending = true;
        }
    }

    fn watch_bar(&mut self, ui: &mut Ui) {
        let watching = self.snapshot.watching;
        let label = if watching {
            "Остановить"
        } else {
            "Ждать BROM"
        };
        let button_width = ui
            .painter()
            .layout_no_wrap(label.to_string(), bold_font(15.0), FG)
            .size()
            .x
            + 44.0;

        egui::Frame::new()
            .fill(SURFACE)
            .stroke(Stroke::new(
                1.0,
                if watching { LINE_HOVER } else { LINE_STRONG },
            ))
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::symmetric(20, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let text_width = (ui.available_width() - button_width - 24.0).max(220.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(text_width, 46.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            let title = if watching {
                                "Ожидание BROM включено"
                            } else {
                                "Режим ожидания BROM"
                            };
                            let note = if watching {
                                "подключите устройство в BROM — оно будет зафиксировано автоматически"
                            } else {
                                "ждёт появления MediaTek BROM и сразу фиксирует устройство через mtkclient"
                            };
                            ui.label(egui::RichText::new(title).font(bold_font(15.0)).color(FG));
                            ui.label(egui::RichText::new(note).font(font(12.0)).color(MUTED));
                        },
                    );
                    ui.add_space((ui.available_width() - button_width).max(0.0));
                    if dark_button(ui, label, Vec2::new(0.0, 44.0)) {
                        self.send(if watching { "watch stop" } else { "watch" });
                    }
                });
            });
        ui.add_space(14.0);
    }

    fn topbar(&mut self, ui: &mut Ui) {
        let latency = format_latency(self.snapshot.latency_ms);
        let backend = if self.snapshot.backend.is_empty() {
            "не найден".to_string()
        } else {
            self.snapshot.backend.clone()
        };
        let c_status = if self.snapshot.c_ready {
            "активна"
        } else {
            "нет"
        };
        let ops = format!("{} операций", self.snapshot.ops);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(
                egui::RichText::new("CoreApp")
                    .font(bold_font(24.0))
                    .color(FG),
            );
            ui.label(
                egui::RichText::new("// C+Rust")
                    .font(bold_font(24.0))
                    .color(MUTED),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if dark_button(ui, "Экспорт", Vec2::new(0.0, 44.0)) {
                    self.send("export");
                }
                ui.add_space(8.0);
                chip(ui, "", &format!("{latency} мс"));
                chip(ui, "", &ops);
                chip(ui, "mtkclient: ", &backend);
                chip(ui, "C: ", c_status);
            });
        });
    }

    fn tabs(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for tab in [Tab::Brom, Tab::Payload, Tab::Mtk, Tab::Tools] {
                if tab_button(ui, tab.label(), self.tab == tab) {
                    self.tab = tab;
                }
            }
        });
    }

    fn prompt_ui(&mut self, ui: &mut Ui) {
        let Some(prompt) = self.prompt.as_ref() else {
            return;
        };
        let (label, hint, button) = match prompt.kind {
            Prompt::Dir => (
                "Каталог для поиска payload",
                "например: /home/user/mtkclient",
                "Найти",
            ),
            Prompt::File => (
                "Путь к payload / DA-файлу",
                "например: /path/to/da.bin",
                "Загрузить",
            ),
            Prompt::Bootloop => (
                "Антибутлуп: стереть userdata/metadata/cache?",
                "введите YES для подтверждения",
                "Выполнить",
            ),
            Prompt::BootPlan => (
                "Путь к stock boot.img (только план)",
                "например: /path/to/boot.img",
                "Проверить",
            ),
            Prompt::BootFlash => (
                "Путь к stock boot.img (запись в boot)",
                "например: /path/to/boot.img",
                "Записать",
            ),
            Prompt::BootSearchPrecise => (
                "Модель телефона (точный поиск boot.img)",
                "например: Redmi Note 10",
                "Найти",
            ),
            Prompt::BootSearchGeneral => (
                "Модель телефона (общий поиск boot.img)",
                "например: Redmi Note 10",
                "Найти",
            ),
        };
        ui.label(egui::RichText::new(label).font(font(13.0)).color(MUTED));
        ui.add_space(6.0);

        let submitted;
        {
            let prompt = self.prompt.as_mut().unwrap();
            submitted = text_capsule(ui, &mut prompt.value, hint, button, prompt.focus);
            prompt.focus = false;
        }

        if submitted {
            let prompt = self.prompt.take().unwrap();
            let value = prompt.value.trim().to_string();
            if !value.is_empty() {
                let cmd = match prompt.kind {
                    Prompt::Dir => Some(format!("payload find \"{}\"", escape_arg(&value))),
                    Prompt::File => Some(format!("payload load \"{}\"", escape_arg(&value))),
                    Prompt::Bootloop => {
                        if value.eq_ignore_ascii_case("yes") || value.eq_ignore_ascii_case("да") {
                            Some("anti-bootloop confirm".to_string())
                        } else {
                            None
                        }
                    }
                    Prompt::BootPlan => {
                        Some(format!("anti-bootloop boot \"{}\"", escape_arg(&value)))
                    }
                    Prompt::BootFlash => Some(format!(
                        "anti-bootloop boot \"{}\" confirm",
                        escape_arg(&value)
                    )),
                    Prompt::BootSearchPrecise => {
                        Some(format!("boot-search --precise \"{}\"", escape_arg(&value)))
                    }
                    Prompt::BootSearchGeneral => {
                        Some(format!("boot-search --general \"{}\"", escape_arg(&value)))
                    }
                };
                if let Some(cmd) = cmd {
                    self.send(cmd);
                }
            }
        } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.prompt = None;
        }
        ui.add_space(14.0);
    }

    fn content(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (title, note) = self.tab.meta();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(title).font(font(13.0)).color(MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(egui::RichText::new(note).font(font(13.0)).color(DIM));
                    });
                });
                ui.add_space(16.0);

                if self.tab == Tab::Brom {
                    self.watch_bar(ui);
                }

                if self.prompt.is_some() {
                    self.prompt_ui(ui);
                }

                if self.tab == Tab::Mtk {
                    let submitted = text_capsule(
                        ui,
                        &mut self.mtk_input,
                        "аргументы mtkclient, например: printgpt",
                        "Выполнить",
                        false,
                    );
                    if submitted {
                        let args = self.mtk_input.trim().to_string();
                        if !args.is_empty() {
                            self.mtk_input.clear();
                            self.send(format!("mtk {args}"));
                        }
                    }
                    ui.add_space(16.0);
                }

                let actions = self.tab.actions();
                if let Some(action) = action_grid(ui, &actions) {
                    if let Some(cmd) = action.cmd {
                        self.send(cmd);
                    } else if let Some(prompt) = action.prompt {
                        self.prompt = Some(PromptState {
                            kind: prompt,
                            value: String::new(),
                            focus: true,
                        });
                    }
                }
                ui.add_space(8.0);
            });
    }

    fn search_window(&mut self, ctx: &egui::Context) {
        if !self.search_open {
            return;
        }
        let Some(search) = self.snapshot.boot_search.clone() else {
            self.search_open = false;
            return;
        };

        let mut open = self.search_open;
        let mut download_url: Option<String> = None;
        egui::Window::new(format!("boot.img [{}] — {}", search.mode, search.query))
            .id(egui::Id::unique("boot-search-window"))
            .open(&mut open)
            .default_width(920.0)
            .default_height(540.0)
            .min_width(520.0)
            .min_height(300.0)
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Ссылки кликабельны. Кнопка «Скачать» сохраняет файл в coreapp-downloads.",
                    )
                    .font(font(12.0))
                    .color(MUTED),
                );
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (i, result) in search.results.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("{}.", i + 1))
                                        .font(font(12.0))
                                        .color(DIM),
                                );
                                let (label, color) = if result.direct {
                                    ("IMG", Color32::from_rgb(74, 222, 128))
                                } else if result.download {
                                    ("FILE", Color32::from_rgb(251, 191, 36))
                                } else {
                                    ("LINK", MUTED)
                                };
                                ui.label(egui::RichText::new(label).font(font(11.0)).color(color));
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.hyperlink_to(
                                    egui::RichText::new(&result.title)
                                        .font(bold_font(14.0))
                                        .color(FG),
                                    result.url.as_str(),
                                );
                                if result.download && ui.small_button("Скачать").clicked() {
                                    download_url = Some(result.url.clone());
                                }
                            });
                            ui.label(egui::RichText::new(&result.url).font(font(11.0)).color(DIM));
                            if !result.snippet.is_empty() {
                                ui.label(
                                    egui::RichText::new(&result.snippet)
                                        .font(font(12.0))
                                        .color(MUTED),
                                );
                            }
                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(6.0);
                        }
                    });
            });

        self.search_open = open;
        if let Some(url) = download_url {
            self.send(format!("download \"{}\"", escape_arg(&url)));
        }
    }

    fn console(&mut self, ui: &mut Ui) {
        egui::Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0, LINE_STRONG))
            .corner_radius(CornerRadius::same(18))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Журнал").font(font(13.0)).color(MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let status = if self.pending {
                            "выполняется..."
                        } else if self.snapshot.watching {
                            "ожидание BROM..."
                        } else if self.snapshot.started {
                            "ядро запущено"
                        } else {
                            "ядро остановлено"
                        };
                        ui.label(egui::RichText::new(status).font(font(13.0)).color(MUTED));
                    });
                });
                ui.add_space(6.0);

                let scroll_h = (ui.available_height() - 66.0).max(60.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), scroll_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                if self.snapshot.log.is_empty() {
                                    ui.label(
                                        egui::RichText::new("Инициализация...")
                                            .font(font(14.0))
                                            .color(DIM),
                                    );
                                }
                                for line in &self.snapshot.log {
                                    log_line(ui, line);
                                }
                            });
                    },
                );
                ui.add_space(8.0);

                let submitted = text_capsule(
                    ui,
                    &mut self.cmd_input,
                    "команда: brom, payload find, mtk printgpt, help",
                    "Отправить",
                    false,
                );
                if submitted {
                    let value = std::mem::take(&mut self.cmd_input);
                    if !value.trim().is_empty() {
                        self.send(value);
                    }
                }
            });
    }
}

impl eframe::App for CoreApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        while let Ok(snapshot) = self.snap_rx.try_recv() {
            self.snapshot = snapshot;
            self.pending = false;
        }

        if let Some(search) = &self.snapshot.boot_search {
            if search.id != self.last_search_id {
                self.last_search_id = search.id;
                self.search_open = true;
            }
        } else {
            self.search_open = false;
        }

        egui::Panel::bottom("console")
            .exact_size(340.0)
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin {
                left: 32,
                right: 32,
                top: 0,
                bottom: 22,
            }))
            .show(ui, |ui| self.console(ui));

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin {
                left: 32,
                right: 32,
                top: 26,
                bottom: 0,
            }))
            .show(ui, |ui| {
                self.topbar(ui);
                ui.add_space(14.0);
                self.tabs(ui);
                ui.add_space(2.0);
                ui.separator();
                ui.add_space(10.0);
                self.content(ui);
            });

        let ctx = ui.ctx().clone();
        self.search_window(&ctx);

        ui.ctx().request_repaint_after(if self.pending {
            Duration::from_millis(80)
        } else {
            Duration::from_millis(400)
        });
    }
}

fn setup_fonts(ctx: &egui::Context) {
    const REGULAR: [&str; 3] = [
        "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    ];
    const BOLD: [&str; 3] = [
        "/usr/share/fonts/TTF/JetBrainsMono-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf",
    ];

    let read_first =
        |paths: &[&str]| -> Option<Vec<u8>> { paths.iter().find_map(|p| std::fs::read(p).ok()) };

    let mut fonts = egui::FontDefinitions::default();
    if let Some(regular) = read_first(&REGULAR) {
        let bold = read_first(&BOLD).unwrap_or_else(|| regular.clone());
        fonts
            .font_data
            .insert("ui".to_owned(), egui::FontData::from_owned(regular).into());
        fonts.font_data.insert(
            "ui_bold".to_owned(),
            egui::FontData::from_owned(bold).into(),
        );
        if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
            list.insert(0, "ui".to_owned());
        }
        if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
            list.insert(0, "ui".to_owned());
        }
    }

    let bold_family = if fonts.font_data.contains_key("ui_bold") {
        vec!["ui_bold".to_owned(), "ui".to_owned()]
    } else {
        fonts
            .families
            .get(&FontFamily::Monospace)
            .cloned()
            .unwrap_or_default()
    };
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), bold_family);

    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context) {
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let mut style = (*ctx.style_of(theme)).clone();
        customize_style(&mut style);
        ctx.set_style_of(theme, style);
    }
}

fn customize_style(style: &mut egui::Style) {
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = PANEL;
    style.visuals.extreme_bg_color = SURFACE;
    style.visuals.faint_bg_color = Color32::from_rgb(10, 10, 12);
    style.visuals.widgets.noninteractive.bg_fill = SURFACE;
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, MUTED);
    style.visuals.widgets.inactive.bg_fill = SURFACE;
    style.visuals.widgets.inactive.weak_bg_fill = SURFACE;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE_STRONG);
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, FG);
    style.visuals.widgets.hovered.bg_fill = SURFACE_HOVER;
    style.visuals.widgets.hovered.weak_bg_fill = SURFACE_HOVER;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, LINE_HOVER);
    style.visuals.widgets.active.bg_fill = SURFACE_HOVER;
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, LINE_HOVER);
    style.visuals.selection.bg_fill = Color32::from_rgb(60, 60, 70);
    style.visuals.selection.stroke = Stroke::new(1.0, FG);
    style.visuals.hyperlink_color = Color32::from_rgb(125, 211, 252);
    style.spacing.item_spacing = Vec2::new(10.0, 10.0);
    style.spacing.button_padding = Vec2::new(14.0, 10.0);

    style.text_styles.insert(egui::TextStyle::Body, font(15.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, font(15.0));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, font(14.0));
    style.text_styles.insert(egui::TextStyle::Small, font(12.0));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, font(24.0));
}

fn format_latency(ms: f64) -> String {
    if ms <= 0.0 {
        "—".to_string()
    } else if ms < 10.0 {
        format!("{ms:.1}")
    } else {
        format!("{ms:.0}")
    }
}

fn escape_arg(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn chip(ui: &mut Ui, prefix: &str, value: &str) {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    job.append(
        prefix,
        0.0,
        TextFormat {
            font_id: font(13.0),
            color: MUTED,
            ..Default::default()
        },
    );
    job.append(
        value,
        0.0,
        TextFormat {
            font_id: bold_font(13.0),
            color: FG,
            ..Default::default()
        },
    );

    let galley = ui.painter().layout_job(job);
    let pad = Vec2::new(15.0, 9.0);
    let size = galley.size() + pad * 2.0;
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(255), SURFACE);
    painter.rect_stroke(
        rect,
        CornerRadius::same(255),
        Stroke::new(1.0, LINE),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, MUTED);
}

fn dark_button(ui: &mut Ui, label: &str, min_size: Vec2) -> bool {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), bold_font(15.0), FG);
    let pad = Vec2::new(22.0, 12.0);
    let desired = galley.size() + pad * 2.0;
    let size = Vec2::new(desired.x.max(min_size.x), desired.y.max(min_size.y));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered();

    let bg = if hovered {
        Color32::from_rgb(35, 35, 41)
    } else {
        SURFACE_HOVER
    };
    let border = if hovered {
        Color32::from_rgb(113, 113, 122)
    } else {
        LINE_HOVER
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(11), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(11),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    let pos = rect.center() - galley.size() / 2.0;
    painter.galley(pos, galley, FG);

    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

fn tab_button(ui: &mut Ui, label: &str, active: bool) -> bool {
    let text_color = if active { FG } else { MUTED };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), bold_font(17.0), text_color);
    let pad = Vec2::new(30.0, 14.0);
    let size = galley.size() + pad * 2.0;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered();

    let bg = if active {
        Color32::from_rgb(28, 28, 33)
    } else if hovered {
        SURFACE_HOVER
    } else {
        SURFACE
    };
    let border = if active {
        Color32::from_rgb(113, 113, 122)
    } else if hovered {
        LINE_STRONG
    } else {
        LINE
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(14), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(14),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, text_color);

    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

fn card(ui: &mut Ui, size: Vec2, title: &str, cmd: &str, dark: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered();

    let bg = if dark {
        Color32::from_rgb(9, 9, 11)
    } else if hovered {
        SURFACE_HOVER
    } else {
        SURFACE
    };
    let border = if dark {
        if hovered {
            LINE_HOVER
        } else {
            LINE
        }
    } else if hovered {
        LINE_HOVER
    } else {
        LINE_STRONG
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(16), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(16),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let title_galley = painter.layout_no_wrap(title.to_string(), bold_font(18.0), FG);
    let cmd_color = if dark { DIM } else { MUTED };
    let cmd_galley = painter.layout_no_wrap(cmd.to_string(), font(12.0), cmd_color);
    painter.galley(rect.min + Vec2::new(24.0, 22.0), title_galley, FG);
    painter.galley(rect.min + Vec2::new(24.0, 52.0), cmd_galley, cmd_color);

    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

fn action_grid(ui: &mut Ui, actions: &[Action]) -> Option<Action> {
    let gap = 14.0;
    let width = ui.available_width();
    let cols = if width < 760.0 {
        1
    } else if width < 1100.0 {
        2
    } else {
        3
    };
    let col_w = (((width - gap * (cols as f32 - 1.0)) / cols as f32).floor() - 1.0).max(120.0);

    let mut clicked = None;
    let mut index = 0;
    while index < actions.len() {
        let end = (index + cols).min(actions.len());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for action in &actions[index..end] {
                if card(
                    ui,
                    Vec2::new(col_w, 104.0),
                    action.title,
                    action.hint,
                    action.dark,
                ) {
                    clicked = Some(action.clone());
                }
            }
        });
        index = end;
        if index < actions.len() {
            ui.add_space(gap);
        }
    }
    clicked
}

fn text_capsule(ui: &mut Ui, value: &mut String, hint: &str, button: &str, focus: bool) -> bool {
    let mut submitted = false;
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, LINE_STRONG))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::symmetric(18, 8))
        .show(ui, |ui| {
            let height = 44.0;
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                Vec2::new(width, height),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let spacing = ui.spacing().item_spacing.x;
                    let button_width = ui
                        .painter()
                        .layout_no_wrap(button.to_string(), bold_font(15.0), FG)
                        .size()
                        .x
                        + 44.0;
                    let field_width = (ui.available_width() - button_width - spacing).max(80.0);

                    let response = ui.add_sized(
                        [field_width, height],
                        egui::TextEdit::singleline(value)
                            .hint_text(egui::RichText::new(hint).color(DIM))
                            .font(font(15.0))
                            .text_color(FG)
                            .frame(egui::Frame::NONE)
                            .desired_width(f32::INFINITY),
                    );
                    if focus {
                        response.request_focus();
                    }

                    let clicked = dark_button(ui, button, Vec2::new(0.0, height));
                    let enter =
                        response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if clicked || enter {
                        submitted = true;
                    }
                },
            );
        });
    submitted
}

fn log_line(ui: &mut Ui, line: &Line) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let color = tag_color(&line.tag);
        ui.label(
            egui::RichText::new(format!("[{}]", line.tag))
                .font(font(14.0))
                .color(color),
        );
        ui.label(
            egui::RichText::new(&line.text)
                .font(font(14.0))
                .color(LOG_TEXT),
        );
    });
    ui.add_space(1.0);
}
