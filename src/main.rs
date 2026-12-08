mod bootsearch;
mod engine;
mod ffi;
mod gui;
mod mtk;
mod server;

use engine::Engine;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if matches!(
        args.first().map(|s| s.as_str()),
        Some("--help") | Some("-h")
    ) {
        usage();
        return;
    }

    if args.is_empty() {
        if let Err(e) = gui::run() {
            eprintln!("не удалось запустить нативный GUI: {e}");
            std::process::exit(1);
        }
        return;
    }

    if args.first().map(|s| s.as_str()) == Some("--serve") {
        server::serve(Engine::new());
        return;
    }

    let mut engine = Engine::new();
    let command = args.join(" ");
    let lines = engine.exec(&command);
    if lines.is_empty() && !engine.is_watching() {
        println!("(нет вывода)");
    }
    for line in lines {
        println!("[{}] {}", line.tag, line.text);
    }

    let mut printed = engine.log.len();
    while engine.is_watching() {
        std::thread::sleep(Duration::from_millis(700));
        engine.tick();
        let start = printed.min(engine.log.len());
        for line in &engine.log[start..] {
            println!("[{}] {}", line.tag, line.text);
        }
        printed = engine.log.len();
        if engine.capture_pending() {
            engine.capture();
            let start = printed.min(engine.log.len());
            for line in &engine.log[start..] {
                println!("[{}] {}", line.tag, line.text);
            }
            printed = engine.log.len();
        }
    }
}

fn usage() {
    println!("CoreApp // C+Rust — MTK BROM toolkit");
    println!();
    println!("Нативный GUI:    coreapp");
    println!("Веб-режим:       coreapp --serve   (http://127.0.0.1:8787/)");
    println!("Разовый вызов:   coreapp <команда>");
    println!();
    println!("Команды:");
    println!("  start                         запустить ядро");
    println!("  status                        состояние");
    println!("  brom | catch                  поймать MediaTek BROM");
    println!("  watch | wait                  ждать BROM и сразу зафиксировать");
    println!("  watch stop | watch auto on|off  управление ожиданием");
    println!("  anti-bootloop [confirm]       план/починка bootloop (стирает данные)");
    println!("    --keep-data | --no-reset    без стирания / без перезагрузки");
    println!("  anti-bootloop boot <img>      план записи stock boot; + confirm — записать");
    println!("  boot-search [--precise|--general] <модель...>  найти boot.img в интернете");
    println!("  download <url>                скачать файл в coreapp-downloads");
    println!("  payload find [dir]            найти payload/DA");
    println!("  payload load <file>           загрузить payload");
    println!("  unlock                        проверка handshake");
    println!("  info                          инфо устройства");
    println!("  mtk <args...>                 прямой вызов mtkclient");
    println!("  export [file]                 сохранить журнал");
    println!("  reset | clear | version | help");
    println!();
    println!("Переменные: COREAPP_ADDR=127.0.0.1:8787, MTK_TIMEOUT=25,");
    println!("            MTK_ANTIBOOTLOOP_TIMEOUT=300, MTKCLIENT_CMD=\"mtk\",");
    println!("            COREAPP_PAYLOAD_DIR=/path, COREAPP_DOWNLOAD_DIR=coreapp-downloads");
}
