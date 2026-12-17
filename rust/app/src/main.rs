//! T3Bot's windows. Everything they show comes from `bot`.

mod bot;
#[cfg(debug_assertions)]
mod demo;
mod view;

use tauri::{State, WebviewUrl, WebviewWindowBuilder};

use crate::{
    bot::Bot,
    view::{Act, View},
};

#[tauri::command]
fn view(bot: State<Bot>) -> View {
    bot.view()
}

#[tauri::command]
fn act(bot: State<Bot>, act: Act) {
    bot.act(act)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let value = |flag: &str| args.iter().position(|it| it == flag).and_then(|at| args.get(at + 1));
    if let Some(file) = value("--demos") {
        std::fs::write(file, serde_json::to_vec(&demo::shots()).unwrap()).unwrap();
        return;
    }
    let name = value("--demo").map_or("chat", String::as_str);
    let bot = Bot::showing(demo::shots().into_iter().find(|it| it.name == name).expect("a demo with that name").view);
    tauri::Builder::default()
        .manage(bot)
        .invoke_handler(tauri::generate_handler![view, act])
        .setup(|app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("main.html".into())).title("T3Bot").build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .unwrap();
}
