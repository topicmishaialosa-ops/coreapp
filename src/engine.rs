use crate::ffi;
use crate::mtk::{self, Backend};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const DOWNLOAD_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) CoreApp/0.1";

#[derive(Clone, Debug)]
pub struct Line {
    pub tag: String,
    pub text: String,
}

impl Line {
    fn new(tag: &str, text: impl Into<String>) -> Self {
        Line {
            tag: tag.to_string(),
            text: text.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct BootSearchState {
    pub id: u64,
    pub query: String,
    pub mode: String,
    pub results: Vec<crate::bootsearch::BootResult>,
}

#[derive(Clone, Default)]
#[allow(dead_code)]
pub struct Snapshot {
    pub started: bool,
    pub watching: bool,
    pub c_ready: bool,
    pub ops: u64,
    pub backend: String,
    pub payload: String,
    pub usb: String,
    pub serial: String,
    pub log: Vec<Line>,
    pub boot_search: Option<BootSearchState>,
    pub latency_ms: f64,
}

pub struct Engine {
    pub started: bool,
    pub watching: bool,
    pub auto_handshake: bool,
    capture_due: bool,
    pub c_ready: bool,
    pub ops: u64,
    pub backend: Option<Backend>,
    pub payload: String,
    pub usb: String,
    pub serial: String,
    pub log: Vec<Line>,
    pub boot_search: Option<BootSearchState>,
    search_seq: u64,
    last_watch: Option<Instant>,
}

impl Engine {
    pub fn new() -> Self {
        let c_ready = ffi::init() && ffi::ready();
        let backend = mtk::detect();

        let mut engine = Engine {
            started: false,
            watching: false,
            auto_handshake: true,
            capture_due: false,
            c_ready,
            ops: 0,
            backend,
            payload: String::new(),
            usb: String::new(),
            serial: String::new(),
            log: Vec::new(),
            boot_search: None,
            search_seq: 0,
            last_watch: None,
        };

        engine.push("system", "Интерфейс готов.");
        if c_ready {
            engine.push(
                "c-core",
                format!(
                    "mtk_hal v{} загружена через FFI (сборка gcc, линковка Rust).",
                    ffi::version()
                ),
            );
        } else {
            engine.push("error", "C-библиотека mtk_hal не инициализирована.");
        }
        match &engine.backend {
            Some(b) => engine.push("mtk", format!("Бэкенд mtkclient: {}", b.label)),
            None => engine.push(
                "warn",
                "mtkclient не найден. Доступна только собственная C-реализация \
                 (CRC, поиск BROM, payload). Установите: pip install mtkclient",
            ),
        }
        engine
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            started: self.started,
            watching: self.watching,
            c_ready: self.c_ready,
            ops: self.ops,
            backend: self
                .backend
                .as_ref()
                .map(|b| b.label.clone())
                .unwrap_or_default(),
            payload: self.payload.clone(),
            usb: self.usb.clone(),
            serial: self.serial.clone(),
            log: self.log.clone(),
            boot_search: self.boot_search.clone(),
            latency_ms: 0.0,
        }
    }

    pub fn is_watching(&self) -> bool {
        self.watching
    }

    pub fn tick(&mut self) -> bool {
        if !self.watching {
            return false;
        }
        let now = Instant::now();
        if let Some(last) = self.last_watch {
            if now.duration_since(last) < Duration::from_millis(700) {
                return false;
            }
        }
        self.last_watch = Some(now);

        let usb = ffi::scan_usb();
        self.usb = usb.text.clone();
        let brom = count_mode(&usb.text, "mode:BROM");
        if brom == 0 {
            return false;
        }

        for line in usb.text.lines() {
            self.push("c-core", format!("usb: {line}"));
        }
        self.push(
            "action",
            format!("BROM зафиксирован: {brom} устройств(о) MediaTek в режиме BROM."),
        );
        self.watching = false;
        self.last_watch = None;
        self.capture_due = self.auto_handshake;

        if !self.auto_handshake {
            self.push(
                "action",
                "Автофиксация выключена (watch auto off). Запустите mtk printgpt вручную.",
            );
        }
        true
    }

    pub fn capture_pending(&self) -> bool {
        self.capture_due
    }

    pub fn capture(&mut self) {
        if !self.capture_due {
            return;
        }
        self.capture_due = false;

        let Some(backend) = self.backend.clone() else {
            self.push(
                "warn",
                "Устройство зафиксировано сканером C, но mtkclient не найден — \
                 handshake недоступен. Установите mtkclient.",
            );
            return;
        };

        self.push(
            "mtk",
            format!("Автофиксация через {}: gettargetconfig", backend.label),
        );
        match backend.run(&["gettargetconfig".to_string()]) {
            Ok(output) => {
                self.log_output(&output);
                let lower = output.to_ascii_lowercase();
                if lower.contains("traceback") || lower.contains("error") {
                    self.push(
                        "warn",
                        "Автофиксация вернула ошибку. Устройство осталось в BROM — \
                         попробуйте: mtk printgpt",
                    );
                } else {
                    self.push(
                        "action",
                        "BROM зафиксирован и подтверждён: связь с устройством установлена.",
                    );
                }
            }
            Err(e) => self.push("error", format!("Автофиксация не удалась: {e}")),
        }
    }

    fn push(&mut self, tag: &str, text: impl Into<String>) {
        self.log.push(Line::new(tag, text));
        if self.log.len() > 800 {
            self.log.drain(0..200);
        }
    }

    fn log_output(&mut self, output: &str) {
        let lines: Vec<String> = output
            .lines()
            .map(|l| l.trim_end().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        if lines.is_empty() {
            self.push("mtk", "(нет вывода)");
            return;
        }
        let shown = lines.len().min(80);
        for line in &lines[..shown] {
            self.push("mtk", line.clone());
        }
        if lines.len() > shown {
            self.push("mtk", format!("... ещё {} строк", lines.len() - shown));
        }
    }

    pub fn exec(&mut self, input: &str) -> Vec<Line> {
        let tokens = tokenize(input);
        if tokens.is_empty() {
            return Vec::new();
        }
        let cmd = tokens[0].to_ascii_lowercase();
        let args = &tokens[1..];

        if cmd == "reset" {
            return self.cmd_reset();
        }
        if cmd == "clear" {
            self.log.clear();
            self.push("system", "Консоль очищена.");
            return self.log.clone();
        }

        let mark = self.log.len();
        self.ops += 1;

        match cmd.as_str() {
            "help" => self.cmd_help(),
            "start" => self.cmd_start(),
            "status" => self.cmd_status(),
            "brom" | "catch" => self.cmd_brom(),
            "watch" | "wait" => self.cmd_watch(args),
            "anti-bootloop" | "antibootloop" | "bootloop" | "fixbootloop" => {
                self.cmd_anti_bootloop(args)
            }
            "boot-search" | "bootsearch" | "find-boot" => self.cmd_boot_search(args),
            "download" | "fetch" => self.cmd_download(args),
            "payload" => self.cmd_payload(args),
            "unlock" => self.cmd_unlock(),
            "info" => self.cmd_info(),
            "mtk" => self.cmd_mtk(args),
            "export" => self.cmd_export(args),
            "version" => self.push(
                "system",
                format!(
                    "coreapp {} | mtk_hal {} | Rust + C (gcc)",
                    env!("CARGO_PKG_VERSION"),
                    ffi::version()
                ),
            ),
            _ => self.push(
                "error",
                format!("Неизвестная команда: «{}». Введите help.", tokens[0]),
            ),
        }

        let from = mark.min(self.log.len());
        self.log[from..].to_vec()
    }

    fn cmd_help(&mut self) {
        let lines = [
            "start — запустить ядро (C-мост + бэкенд)",
            "status — состояние ядра, бэкенда и последних сканирований",
            "brom | catch — поймать MediaTek BROM (USB VID 0e8d + serial)",
            "watch | wait — ждать BROM в фоне и сразу зафиксировать устройство",
            "watch stop — остановить ожидание | watch auto on|off — автофиксация",
            "anti-bootloop — план починки bootloop; anti-bootloop confirm — выполнить",
            "  флаги: --keep-data (без стирания), --no-reset (без перезагрузки)",
            "anti-bootloop boot <img> — план записи stock boot; + confirm — записать",
            "  флаги boot: --partition boot, --verity, --no-reset, --force",
            "boot-search [--precise|--general] <модель> — найти boot.img (только ссылки)",
            "  precise — точная модель (по умолчанию), general — шире; close — закрыть окно",
            "payload find [dir] — найти payload/DA в каталоге (по умолчанию несколько путей)",
            "payload load <file> — загрузить payload и посчитать CRC",
            "payload info — сведения о текущем payload",
            "unlock — проверить handshake и подсказать шаги разблокировки",
            "info — инфо об устройстве (mtk printgpt, если есть бэкенд)",
            "mtk <args...> — прямой вызов mtkclient, например: mtk printgpt",
            "export [file] — сохранить журнал в файл (по умолчанию coreapp-log.txt)",
            "reset — сбросить состояние | clear — очистить лог | version",
        ];
        for l in lines {
            self.push("help", l);
        }
    }

    fn cmd_start(&mut self) {
        self.push("action", "Запуск ядра: инициализация C-моста и бэкенда...");
        self.c_ready = ffi::init();
        if self.c_ready {
            self.push(
                "c-core",
                format!(
                    "Готов к вызову нативных функций через FFI (v{}).",
                    ffi::version()
                ),
            );
        } else {
            self.push("error", "Не удалось инициализировать C-ядро.");
        }

        if self.backend.is_none() {
            self.backend = mtk::detect();
        }
        match &self.backend {
            Some(b) => self.push("mtk", format!("Активный бэкенд: {}", b.label)),
            None => self.push(
                "warn",
                "mtkclient не обнаружен: собственные функции C доступны, \
                 операции с устройством — нет.",
            ),
        }
        self.started = true;
        self.push("action", "Ядро запущено.");
    }

    fn cmd_status(&mut self) {
        self.push(
            "c-core",
            format!(
                "mtk_hal v{} | {} | ops(C)={}",
                ffi::version(),
                if self.c_ready {
                    "готова"
                } else {
                    "не готова"
                },
                ffi::ops()
            ),
        );
        let backend = match &self.backend {
            Some(b) => b.label.clone(),
            None => "не найден (только C)".to_string(),
        };
        self.push(
            "action",
            format!(
                "Ядро: {} | операций: {} | бэкенд: {}",
                if self.started {
                    "запущено"
                } else {
                    "остановлено"
                },
                self.ops,
                backend
            ),
        );
        if self.watching {
            self.push(
                "action",
                format!(
                    "Ожидание BROM активно | автофиксация: {}",
                    if self.auto_handshake {
                        "вкл"
                    } else {
                        "выкл"
                    }
                ),
            );
        }
        if !self.usb.is_empty() {
            self.push("action", format!("USB: {}", self.usb.replace('\n', " | ")));
        }
        if !self.serial.is_empty() {
            self.push(
                "action",
                format!("Serial: {}", self.serial.replace('\n', " ")),
            );
        }
        if !self.payload.is_empty() {
            self.push("action", format!("Payload: {}", self.payload));
        }
    }

    fn cmd_brom(&mut self) {
        self.push("action", "Поиск MediaTek BROM (USB VID 0e8d)...");

        let usb = ffi::scan_usb();
        self.usb = usb.text.clone();
        for line in usb.text.lines() {
            self.push("c-core", format!("usb: {line}"));
        }

        let serial = ffi::scan_serial();
        self.serial = serial.text.clone();
        for line in serial.text.lines() {
            self.push("c-core", format!("serial: {line}"));
        }

        let brom = count_mode(&usb.text, "mode:BROM");
        if brom > 0 {
            self.push(
                "action",
                format!("BROM найден: {brom} устройств(о) MediaTek в режиме BROM."),
            );
        } else if usb.count > 0 {
            self.push(
                "warn",
                format!(
                    "Найдено {} MediaTek USB-устройств(о), но ни одно не в BROM \
                     (вероятно модем/WWAN). Переведите телефон в BROM.",
                    usb.count
                ),
            );
        } else {
            self.push(
                "warn",
                "BROM не найден. Выключите телефон, зажмите Vol+/Vol- (или замкните \
                 TP/тестпоинт), затем подключите USB. Для mtkclient: mtk printgpt",
            );
        }
    }

    fn cmd_watch(&mut self, args: &[String]) {
        let sub = args.first().map(|s| s.to_ascii_lowercase());
        match sub.as_deref() {
            None | Some("start") | Some("on") => {
                self.watching = true;
                self.last_watch = None;
                self.push(
                    "action",
                    "Режим ожидания BROM включён: подключите устройство в BROM \
                     (Vol+/Vol- или тестпоинт).",
                );
                self.tick();
                if self.watching {
                    self.push("action", "BROM пока не найден — продолжаю ждать в фоне.");
                }
                if self.capture_pending() {
                    self.capture();
                }
            }
            Some("stop") | Some("off") => {
                if self.watching {
                    self.watching = false;
                    self.last_watch = None;
                    self.push("action", "Ожидание BROM остановлено.");
                } else {
                    self.push("action", "Режим ожидания BROM уже выключен.");
                }
            }
            Some("auto") => {
                let enable = match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                    None | Some("on") | Some("yes") | Some("1") => true,
                    Some("off") | Some("no") | Some("0") => false,
                    _ => {
                        self.push("error", "Использование: watch auto on|off");
                        return;
                    }
                };
                self.auto_handshake = enable;
                self.push(
                    "action",
                    if enable {
                        "Автофиксация BROM включена (gettargetconfig)."
                    } else {
                        "Автофиксация BROM выключена."
                    },
                );
            }
            Some("status") => self.push(
                "action",
                format!(
                    "Ожидание BROM: {} | автофиксация: {}",
                    if self.watching {
                        "включено"
                    } else {
                        "выключено"
                    },
                    if self.auto_handshake {
                        "вкл"
                    } else {
                        "выкл"
                    }
                ),
            ),
            _ => self.push(
                "error",
                "Использование: watch [start|stop|auto on|off|status]",
            ),
        }
    }

    fn cmd_payload(&mut self, args: &[String]) {
        let sub = args
            .first()
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_else(|| "info".to_string());

        match sub.as_str() {
            "find" => {
                let dirs = if let Some(dir) = args.get(1) {
                    vec![dir.clone()]
                } else {
                    search_dirs()
                };

                self.push("action", "Поиск payload/DA...");
                let mut found: Option<ffi::PayloadInfo> = None;
                for dir in &dirs {
                    if let Some(info) = ffi::find_payload(dir) {
                        self.push("c-core", format!("Кандидат: {}", info.path));
                        if found.is_none() {
                            found = Some(info);
                        }
                    }
                }
                match found {
                    Some(info) => {
                        self.push(
                            "action",
                            format!(
                                "Payload найден: {} ({} байт, CRC32 {:08X})",
                                info.path, info.size, info.crc32
                            ),
                        );
                        self.payload = info.path;
                    }
                    None => {
                        self.push(
                            "warn",
                            format!(
                                "Payload не найден в: {}. Укажите каталог: payload find /path",
                                dirs.join(", ")
                            ),
                        );
                    }
                }
            }
            "load" => {
                let Some(path) = args.get(1) else {
                    self.push("error", "Использование: payload load <file>");
                    return;
                };
                if !ffi::path_exists(path) {
                    self.push("error", format!("Файл не найден: {path}"));
                    return;
                }
                match ffi::hash_file(path) {
                    Some(h) => {
                        self.push(
                            "action",
                            format!(
                                "Payload загружен: {} ({} байт, CRC32 {:08X}, CRC16 {:04X})",
                                h.path.display(),
                                h.size,
                                h.crc32,
                                h.crc16
                            ),
                        );
                        self.payload = path.clone();
                    }
                    None => {
                        let err = ffi::last_error();
                        self.push("error", format!("Не удалось прочитать payload: {err}"));
                    }
                }
            }
            "info" => {
                if self.payload.is_empty() {
                    self.push(
                        "warn",
                        "Payload не выбран. Используйте: payload find | payload load <file>",
                    );
                    return;
                }
                let path = self.payload.clone();
                match ffi::hash_file(&path) {
                    Some(h) => self.push(
                        "action",
                        format!(
                            "Payload: {} ({} байт, CRC32 {:08X}, CRC16 {:04X})",
                            h.path.display(),
                            h.size,
                            h.crc32,
                            h.crc16
                        ),
                    ),
                    None => {
                        let err = ffi::last_error();
                        self.push("error", format!("Payload недоступен: {err}"));
                    }
                }
            }
            _ => self.push(
                "error",
                "Использование: payload find [dir] | payload load <file> | payload info",
            ),
        }
    }

    fn cmd_unlock(&mut self) {
        self.push(
            "action",
            "Попытка разблокировки: проверка связи с устройством...",
        );

        let usb = ffi::scan_usb();
        self.usb = usb.text.clone();
        let brom = count_mode(&usb.text, "mode:BROM");
        if brom == 0 {
            self.push(
                "warn",
                "Устройство в BROM не найдено. Переведите телефон в BROM и повторите. \
                 Собственная C-реализация умеет только сканировать, полный handshake \
                 требует mtkclient.",
            );
            return;
        }

        let Some(backend) = self.backend.clone() else {
            self.push(
                "error",
                "mtkclient не установлен. Установите: pip install mtkclient, \
                 затем повторите unlock.",
            );
            return;
        };

        self.push(
            "mtk",
            format!("Запуск handshake через {}: printgpt", backend.label),
        );
        match backend.run(&["printgpt".to_string()]) {
            Ok(output) => {
                self.log_output(&output);
                let lower = output.to_ascii_lowercase();
                if lower.contains("traceback") || lower.contains("error") {
                    self.push(
                        "error",
                        "Handshake не удался. Проверьте драйвер/права (udev) и режим BROM.",
                    );
                } else {
                    self.push(
                        "action",
                        "Handshake выполнен. Автоматическая разблокировка не выполняется \
                         из соображений безопасности: используйте mtk e ... / fastboot oem unlock \
                         осознанно.",
                    );
                }
            }
            Err(e) => self.push("error", format!("Ошибка mtkclient: {e}")),
        }
    }

    fn cmd_download(&mut self, args: &[String]) {
        let url = args.join(" ").trim().to_string();
        if url.is_empty() {
            self.push("error", "Использование: download <url>");
            return;
        }
        if !url.starts_with("http://") && !url.starts_with("https://") {
            self.push(
                "error",
                "Скачивание поддерживает только http:// и https://.",
            );
            return;
        }

        let dir = std::env::var("COREAPP_DOWNLOAD_DIR")
            .unwrap_or_else(|_| "coreapp-downloads".to_string());
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.push("error", format!("Не удалось создать каталог {dir}: {e}"));
            return;
        }

        self.push("action", format!("Скачивание: {url}"));
        self.push("search", format!("Каталог: {dir}. Это может занять время."));

        let output = Command::new("curl")
            .args([
                "-fLJ",
                "--retry",
                "2",
                "--connect-timeout",
                "10",
                "--max-time",
                "900",
                "-A",
                DOWNLOAD_AGENT,
                "--output-dir",
                &dir,
                "-O",
                &url,
                "--write-out",
                "%{filename_effective}",
            ])
            .output();

        let result = match output {
            Ok(output) if output.status.success() => {
                let remote_name = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if remote_name.is_empty() {
                    Err("curl не сообщил имя файла".to_string())
                } else {
                    Ok(remote_name)
                }
            }
            Ok(output) => {
                let err = String::from_utf8_lossy(&output.stderr);
                Err(err.trim().to_string())
            }
            Err(e) => Err(e.to_string()),
        };

        let path = match result {
            Ok(remote_name) => {
                let candidate = Path::new(&remote_name);
                if candidate.is_absolute() {
                    remote_name
                } else {
                    format!("{dir}/{remote_name}")
                }
            }
            Err(_) => {
                let fallback = Path::new(&dir).join(download_filename(&url));
                let output = Command::new("curl")
                    .args([
                        "-fL",
                        "--retry",
                        "2",
                        "--connect-timeout",
                        "10",
                        "--max-time",
                        "900",
                        "-A",
                        DOWNLOAD_AGENT,
                        "-o",
                    ])
                    .arg(&fallback)
                    .arg(&url)
                    .output();
                match output {
                    Ok(output) if output.status.success() => fallback.display().to_string(),
                    Ok(output) => {
                        let err = String::from_utf8_lossy(&output.stderr);
                        self.push("error", format!("Скачивание не удалось: {}", err.trim()));
                        return;
                    }
                    Err(e) => {
                        self.push("error", format!("Не удалось запустить curl: {e}"));
                        return;
                    }
                }
            }
        };

        let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        self.push("action", format!("Скачано: {path} ({size} байт)"));
    }

    fn cmd_boot_search(&mut self, args: &[String]) {
        let mut mode = crate::bootsearch::SearchMode::Precise;
        let mut words: Vec<String> = Vec::new();

        for arg in args {
            let lower = arg.to_ascii_lowercase();
            if matches!(lower.as_str(), "close" | "clear" | "hide" | "stop") {
                if self.boot_search.is_some() {
                    self.boot_search = None;
                    self.push("action", "Окно результатов поиска закрыто.");
                } else {
                    self.push("action", "Окно результатов поиска уже закрыто.");
                }
                return;
            }
            if matches!(
                lower.as_str(),
                "precise" | "exact" | "точный" | "точно" | "--precise" | "--exact"
            ) {
                mode = crate::bootsearch::SearchMode::Precise;
            } else if matches!(
                lower.as_str(),
                "general" | "broad" | "all" | "общий" | "обще" | "--general" | "--broad"
            ) {
                mode = crate::bootsearch::SearchMode::General;
            } else {
                words.push(arg.clone());
            }
        }

        let model = words.join(" ").trim().to_string();
        if model.is_empty() {
            self.push(
                "error",
                "Использование: boot-search [--precise|--general] <модель телефона>",
            );
            return;
        }

        self.search_seq += 1;
        let id = self.search_seq;
        self.boot_search = None;
        self.push(
            "action",
            format!("Поиск boot.img [{}]: {model}", mode.label()),
        );
        self.push(
            "search",
            "Источник: DuckDuckGo/Bing. Для найденных файлов доступна кнопка «Скачать».",
        );

        match crate::bootsearch::search(&model, mode) {
            Ok(results) => {
                self.boot_search = Some(BootSearchState {
                    id,
                    query: model.clone(),
                    mode: mode.label().to_string(),
                    results: results.clone(),
                });
                self.push("action", format!("Найдено результатов: {}.", results.len()));
                for (i, result) in results.iter().enumerate() {
                    let kind = if result.direct {
                        "IMG"
                    } else if result.download {
                        "FILE"
                    } else {
                        "LINK"
                    };
                    self.push("search", format!("{}. [{}] {}", i + 1, kind, result.title));
                    self.push("search", format!("   {}", result.url));
                    if result.download {
                        self.push("search", format!("   скачать: download \"{}\"", result.url));
                    }
                    if !result.snippet.is_empty() {
                        self.push("search", format!("   {}", result.snippet));
                    }
                }
                self.push(
                    "warn",
                    "Проверяйте модель, прошивку и источник. Случайный boot.img может не загрузиться.",
                );
            }
            Err(e) => self.push("error", format!("Поиск не удался: {e}")),
        }
    }

    fn cmd_anti_bootloop(&mut self, args: &[String]) {
        let sub = args.first().map(|s| s.to_ascii_lowercase());
        if matches!(
            sub.as_deref(),
            Some("boot") | Some("flash-boot") | Some("fix-boot")
        ) {
            self.cmd_anti_bootloop_boot(args);
            return;
        }
        let confirmed = matches!(
            sub.as_deref(),
            Some("confirm")
                | Some("yes")
                | Some("run")
                | Some("start")
                | Some("--yes")
                | Some("--confirm")
                | Some("-y")
        );
        let keep_data = args
            .iter()
            .any(|a| matches!(a.as_str(), "--keep-data" | "keep-data"));
        let no_reset = args
            .iter()
            .any(|a| matches!(a.as_str(), "--no-reset" | "no-reset"));

        let backend = self.backend.clone();

        if !confirmed {
            self.push(
                "warn",
                "Антибутлуп: это план. Без confirm ничего не выполнено.",
            );
            self.push(
                "action",
                "1. mtk da vbmeta 3 — отключить dm-verity и verification.",
            );
            if keep_data {
                self.push("action", "2. Данные сохраняются (--keep-data).");
            } else {
                self.push(
                    "warn",
                    "2. mtk e userdata,metadata,md_udc,cache — данные будут стёрты.",
                );
            }
            if no_reset {
                self.push("action", "3. reset пропущен (--no-reset).");
            } else {
                self.push("action", "3. mtk reset — перезагрузка устройства.");
            }
            self.push(
                "action",
                "Запуск: anti-bootloop confirm [--keep-data] [--no-reset]",
            );
            self.push(
                "warn",
                "Полный режим необратимо удаляет userdata, metadata, md_udc и cache.",
            );
            if backend.is_none() {
                self.push(
                    "error",
                    "mtkclient не найден: выполнить антибутлуп не получится.",
                );
            }
            return;
        }

        let Some(backend) = backend else {
            self.push(
                "error",
                "mtkclient не найден. Установите mtkclient или задайте MTKCLIENT_CMD.",
            );
            return;
        };

        let usb = ffi::scan_usb();
        self.usb = usb.text.clone();
        for line in usb.text.lines() {
            self.push("c-core", format!("usb: {line}"));
        }
        let brom = count_mode(&usb.text, "mode:BROM");
        if brom == 0 {
            self.push(
                "warn",
                "Для антибутлупа нужен BROM: выключите телефон, зажмите Vol+/Vol- \
                 (или тестпоинт) и подключите USB, затем повторите команду.",
            );
            return;
        }

        let secs = std::env::var("MTK_ANTIBOOTLOOP_TIMEOUT")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(300)
            .max(30);
        let timeout = Duration::from_secs(secs);

        self.push(
            "action",
            format!(
                "Антибутлуп начат: BROM найден ({}), таймаут шага {} с.",
                brom, secs
            ),
        );

        if !self.run_anti_step(&backend, &["da", "vbmeta", "3"], timeout, false) {
            self.push(
                "warn",
                "Антибутлуп остановлен на vbmeta. reset не отправлен.",
            );
            return;
        }

        if !keep_data {
            if !self.run_anti_step(&backend, &["e", "userdata"], timeout, false) {
                self.push(
                    "warn",
                    "Не удалось стереть userdata. Антибутлуп остановлен, reset не отправлен.",
                );
                return;
            }
            if !self.run_anti_step(&backend, &["e", "metadata,md_udc,cache"], timeout, true) {
                self.push(
                    "warn",
                    "Служебные разделы удалены не полностью; продолжаю перезагрузку.",
                );
            }
        }

        if !no_reset && !self.run_anti_step(&backend, &["reset"], timeout, false) {
            self.push(
                "warn",
                "Reset не выполнен. Перезагрузите устройство вручную.",
            );
            return;
        }

        self.push(
            "action",
            "Антибутлуп завершён. Если загрузка не восстановилась, прошейте stock boot/vbmeta.",
        );
    }

    fn cmd_anti_bootloop_boot(&mut self, args: &[String]) {
        let Some(file) = args.get(1) else {
            self.push(
                "error",
                "Использование: anti-bootloop boot <boot.img> [confirm] [--partition boot]",
            );
            return;
        };
        if file.starts_with('-') {
            self.push(
                "error",
                "Укажите путь к boot.img: anti-bootloop boot <boot.img> [confirm]",
            );
            return;
        }

        let rest = &args[2..];
        let confirmed = rest.iter().any(|a| {
            matches!(
                a.to_ascii_lowercase().as_str(),
                "confirm" | "yes" | "run" | "--yes" | "--confirm" | "-y"
            )
        });
        let no_reset = rest
            .iter()
            .any(|a| matches!(a.as_str(), "--no-reset" | "no-reset"));
        let verity = rest.iter().any(|a| a == "--verity");
        let force = rest.iter().any(|a| a == "--force");
        let partition = flag_value(rest, "--partition").unwrap_or_else(|| "boot".to_string());

        let meta = match std::fs::metadata(file) {
            Ok(m) => m,
            Err(e) => {
                self.push("error", format!("Не удалось открыть boot.img: {e}"));
                return;
            }
        };
        if !meta.is_file() {
            self.push("error", format!("Это не файл: {file}"));
            return;
        }
        if meta.len() == 0 {
            self.push("error", "boot.img пустой.");
            return;
        }

        let magic = match boot_image_magic(file) {
            Ok(m) => m,
            Err(e) => {
                if !force {
                    self.push("error", e);
                    self.push("warn", "Если уверены в образе, добавьте --force к команде.");
                    return;
                }
                "неизвестный формат (--force)"
            }
        };

        if !confirmed {
            self.push(
                "warn",
                "Починка boot: это план. Ничего не записано без confirm.",
            );
            self.push(
                "action",
                format!(
                    "Файл: {} ({:.1} МиБ, {})",
                    file,
                    meta.len() as f64 / (1024.0 * 1024.0),
                    magic
                ),
            );
            self.push("action", format!("Раздел: {partition}"));
            let mut step = 1;
            self.push(
                "action",
                format!("{step}. Резервная копия {partition} в coreapp-backups/."),
            );
            step += 1;
            self.push(
                "action",
                format!("{step}. mtk w {partition} <boot.img> — запись образа."),
            );
            step += 1;
            if verity {
                self.push(
                    "action",
                    format!("{step}. mtk da vbmeta 3 — отключить verity."),
                );
                step += 1;
            }
            if no_reset {
                self.push("action", "reset пропущен (--no-reset).");
            } else {
                self.push("action", format!("{step}. mtk reset — перезагрузка."));
            }
            self.push("action", "Данные не стираются.");
            self.push(
                "action",
                format!(
                    "Запуск: anti-bootloop boot \"{}\" confirm [--partition {}] [--verity]",
                    file, partition
                ),
            );
            self.push(
                "warn",
                "boot — критический раздел. Образ должен быть от точно такой же модели и прошивки.",
            );
            return;
        }

        let Some(backend) = self.backend.clone() else {
            self.push(
                "error",
                "mtkclient не найден. Установите mtkclient или задайте MTKCLIENT_CMD.",
            );
            return;
        };

        let usb = ffi::scan_usb();
        self.usb = usb.text.clone();
        for line in usb.text.lines() {
            self.push("c-core", format!("usb: {line}"));
        }
        let brom = count_mode(&usb.text, "mode:BROM");
        if brom == 0 {
            self.push(
                "warn",
                "Для записи boot нужен BROM: выключите телефон, зажмите Vol+/Vol- \
                 (или тестпоинт) и подключите USB, затем повторите команду.",
            );
            return;
        }

        let secs = std::env::var("MTK_ANTIBOOTLOOP_TIMEOUT")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(300)
            .max(30);
        let timeout = Duration::from_secs(secs);

        self.push(
            "action",
            format!(
                "Починка boot начата: BROM найден ({}), раздел {}, таймаут {} с.",
                brom, partition, secs
            ),
        );

        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let safe_part: String = partition
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let backup_dir = "coreapp-backups";
        if let Err(e) = std::fs::create_dir_all(backup_dir) {
            self.push(
                "warn",
                format!("Не удалось создать {backup_dir}: {e}. Пропускаю резервную копию."),
            );
        } else {
            let backup = format!("{backup_dir}/{safe_part}-{stamp}.img");
            let backup_args = vec!["r".to_string(), partition.clone(), backup.clone()];
            self.push(
                "mtk",
                format!("$ {} {}", backend.label, backup_args.join(" ")),
            );
            match backend.run_with_timeout(&backup_args, timeout) {
                Ok(output) => {
                    self.log_output(&output);
                    let lower = output.to_ascii_lowercase();
                    if lower.contains("traceback")
                        || lower.contains("failed")
                        || lower.contains("error")
                    {
                        self.push(
                            "warn",
                            format!("Резервная копия не удалась; продолжаю запись {partition}."),
                        );
                    } else {
                        self.push("action", format!("Резервная копия: {backup}"));
                    }
                }
                Err(e) => self.push(
                    "warn",
                    format!("Резервная копия не удалась: {e}. Продолжаю запись."),
                ),
            }
        }

        if !self.run_anti_step(
            &backend,
            &["w", partition.as_str(), file.as_str()],
            timeout,
            false,
        ) {
            self.push("warn", "Запись boot не удалась. reset не отправлен.");
            return;
        }

        if verity && !self.run_anti_step(&backend, &["da", "vbmeta", "3"], timeout, false) {
            self.push(
                "warn",
                "Boot записан, но vbmeta не пропатчен. reset не отправлен.",
            );
            return;
        }

        if !no_reset && !self.run_anti_step(&backend, &["reset"], timeout, false) {
            self.push(
                "warn",
                "Reset не выполнен. Перезагрузите устройство вручную.",
            );
            return;
        }

        self.push(
            "action",
            "Boot восстановлен, данные не стирались. Если устройство не загрузилось — проверьте образ и модель.",
        );
    }

    fn run_anti_step<S: AsRef<str>>(
        &mut self,
        backend: &Backend,
        args: &[S],
        timeout: Duration,
        tolerant: bool,
    ) -> bool {
        let parts: Vec<&str> = args.iter().map(|s| s.as_ref()).collect();
        self.push("mtk", format!("$ {} {}", backend.label, parts.join(" ")));
        let owned: Vec<String> = parts.iter().map(|s| s.to_string()).collect();
        match backend.run_with_timeout(&owned, timeout) {
            Ok(output) => {
                self.log_output(&output);
                let lower = output.to_ascii_lowercase();
                let mut failed = lower.contains("traceback");
                if tolerant {
                    failed |= lower.contains("failed to format sector");
                } else {
                    failed |= lower.contains("error") || lower.contains("failed");
                }
                if failed {
                    self.push("error", format!("Шаг не выполнен: {}", parts.join(" ")));
                    false
                } else {
                    true
                }
            }
            Err(e) => {
                self.push("error", format!("Ошибка mtkclient: {e}"));
                false
            }
        }
    }

    fn cmd_info(&mut self) {
        let usb = ffi::scan_usb();
        self.usb = usb.text.clone();
        let serial = ffi::scan_serial();
        self.serial = serial.text.clone();
        self.push(
            "c-core",
            format!(
                "USB: {} | serial: {}",
                usb.text.replace('\n', " | "),
                serial.text.replace('\n', " ")
            ),
        );

        let Some(backend) = self.backend.clone() else {
            self.push(
                "warn",
                "mtkclient не найден: полное инфо об устройстве недоступно.",
            );
            return;
        };
        let brom = count_mode(&usb.text, "mode:BROM");
        if brom == 0 {
            self.push(
                "warn",
                "Устройство не в BROM: printgpt пропущен (есть только модем/иное).",
            );
            return;
        }

        self.push("mtk", "mtk printgpt...");
        match backend.run(&["printgpt".to_string()]) {
            Ok(output) => self.log_output(&output),
            Err(e) => self.push("error", format!("Ошибка mtkclient: {e}")),
        }
    }

    fn cmd_mtk(&mut self, args: &[String]) {
        if args.is_empty() {
            self.push(
                "error",
                "Использование: mtk <args...> (например: mtk printgpt)",
            );
            return;
        }
        let Some(backend) = self.backend.clone() else {
            self.push(
                "error",
                "mtkclient не найден. pip install mtkclient либо задайте MTKCLIENT_CMD.",
            );
            return;
        };
        self.push("mtk", format!("$ {} {}", backend.label, args.join(" ")));
        match backend.run(args) {
            Ok(output) => self.log_output(&output),
            Err(e) => self.push("error", format!("Ошибка mtkclient: {e}")),
        }
    }

    fn cmd_export(&mut self, args: &[String]) {
        let path = args
            .first()
            .cloned()
            .unwrap_or_else(|| "coreapp-log.txt".to_string());
        let text = self.log_text();
        match std::fs::write(&path, text) {
            Ok(()) => self.push("action", format!("Журнал сохранён: {path}")),
            Err(e) => self.push("error", format!("Не удалось сохранить журнал: {e}")),
        }
    }

    pub fn log_text(&self) -> String {
        let mut s = String::new();
        for line in &self.log {
            s.push_str(&format!("[{}] {}\n", line.tag, line.text));
        }
        s
    }

    fn cmd_reset(&mut self) -> Vec<Line> {
        ffi::reset();
        self.started = false;
        self.watching = false;
        self.capture_due = false;
        self.last_watch = None;
        self.ops = 0;
        self.payload.clear();
        self.usb.clear();
        self.serial.clear();
        self.boot_search = None;
        self.search_seq = 0;
        self.log.clear();
        self.push("action", "Сброс состояния выполнен");
        self.log.clone()
    }
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    let mut i = 0;
    while i < args.len() {
        if args[i] == name {
            return args.get(i + 1).cloned();
        }
        if let Some(value) = args[i].strip_prefix(&prefix) {
            return Some(value.to_string());
        }
        i += 1;
    }
    None
}

fn boot_image_magic(path: &str) -> Result<&'static str, String> {
    let mut file = File::open(path).map_err(|e| format!("Не удалось открыть boot.img: {e}"))?;
    let mut head = [0u8; 8];
    let mut read = 0;
    while read < head.len() {
        match file.read(&mut head[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(e) => return Err(format!("Не удалось прочитать boot.img: {e}")),
        }
    }
    if read >= 8 && &head == b"ANDROID!" {
        return Ok("Android boot");
    }
    if read >= 8 && &head == b"VNDRBOOT" {
        return Ok("Android vendor boot");
    }
    Err("Файл не похож на Android boot image (нет ANDROID! или VNDRBOOT).".to_string())
}

fn count_mode(text: &str, needle: &str) -> usize {
    text.lines().filter(|line| line.contains(needle)).count()
}

fn search_dirs() -> Vec<String> {
    let mut dirs: Vec<String> = Vec::new();
    if let Ok(dir) = std::env::var("COREAPP_PAYLOAD_DIR") {
        dirs.push(dir);
    }
    dirs.push("payloads".to_string());
    dirs.push(".".to_string());
    dirs.push("/usr/share/mtkclient".to_string());
    dirs.push("/opt/mtkclient".to_string());
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        dirs.push(home.join("mtkclient").to_string_lossy().into_owned());
        dirs.push(
            home.join(".local/share/mtkclient")
                .to_string_lossy()
                .into_owned(),
        );
    }
    dirs
}

fn download_filename(url: &str) -> String {
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    let mut last = clean
        .rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or("download.bin");
    if last == "download" {
        last = if clean.contains("boot.img") {
            "boot.img"
        } else {
            "firmware.bin"
        };
    }
    let sanitized: String = last
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "download.bin".to_string()
    } else if sanitized.contains('.') {
        sanitized
    } else {
        format!("{sanitized}.bin")
    }
}

fn tokenize(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has = false;
    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                    }
                } else {
                    cur.push(c);
                }
                has = true;
            }
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                    has = true;
                } else if c.is_whitespace() {
                    if has {
                        out.push(std::mem::take(&mut cur));
                        has = false;
                    }
                } else {
                    cur.push(c);
                    has = true;
                }
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}
