mod app_info;

use tauri_specta::{collect_commands, Builder};

pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new().commands(collect_commands![app_info::app_info])
}

#[cfg(debug_assertions)]
fn export_ts(builder: &Builder<tauri::Wry>) -> Result<(), Box<dyn std::error::Error>> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/ipc/bindings.ts");
    builder.export(
        specta_typescript::Typescript::default()
            .header("// Сгенерировано tauri-specta. Не править вручную: `npm run bindings`.\n/* eslint-disable */"),
        path,
    )?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = specta_builder();

    #[cfg(debug_assertions)]
    if let Err(err) = export_ts(&builder) {
        eprintln!("не удалось записать биндинги: {err}");
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app)?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    #[test]
    fn export_bindings() {
        super::export_ts(&super::specta_builder()).expect("export bindings");
    }
}
