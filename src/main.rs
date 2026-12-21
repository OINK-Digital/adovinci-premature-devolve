mod agent;
mod native;
mod desktop;
mod player;
mod sound;
use adovinci::store::Store;
use serde_json::{Value, json};
use std::{io::BufRead, path::PathBuf};
fn main() {
    let mut args = std::env::args_os().skip(1);
    let file = args.next().map(PathBuf::from);
    if file.as_deref() == Some(std::path::Path::new("install-luts")) {
        let Some(root) = args.next() else {
            eprintln!("adovinci install-luts FOLDER");
            std::process::exit(2)
        };
        match adovinci::luts::install(&PathBuf::from(root)) {
            Ok(count) => println!("Installed {count} LUTs"),
            Err(err) => {
                eprintln!("{err:#}");
                std::process::exit(1)
            }
        }
        return;
    }
    if file
        .as_ref()
        .is_some_and(|f| f == std::path::Path::new("api"))
    {
        let Some(path) = args.next() else {
            eprintln!("adovinci api PROJECT.ado < requests.jsonl");
            std::process::exit(2)
        };
        let mut failed = false;
        let mut session = agent::Session::default();
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line.trim().is_empty() {
                continue;
            }
            let result = (|| -> anyhow::Result<Value> {
                let req: Value = serde_json::from_str(&line)?;
                session.call(Store::new(&path)?, req)
            })();
            match result {
                Ok(v) => println!("{}", json!({"ok":true,"result":v})),
                Err(e) => {
                    failed = true;
                    println!("{}", json!({"ok":false,"error":format!("{e:#}")}))
                }
            }
        }
        if !session.finish() || failed {
            std::process::exit(1)
        }
        return;
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1440., 900.])
            .with_min_inner_size([940., 640.]),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(
        "AdoVinci Premature Devolve",
        options,
        Box::new(move |cc| Ok(Box::new(desktop::Editor::new(cc, file)))),
    ) {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
