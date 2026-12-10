mod app_info;
pub mod audio;
pub mod export;
pub mod library;
pub mod model;
pub mod session;
mod window_guard;

use tauri::webview::PageLoadEvent;
use tauri::Manager;
use tauri_plugin_window_state::StateFlags;
use tauri_specta::{collect_commands, collect_events, Builder};

pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            app_info::app_info,
            library::pick_library_root,
            library::scan_library,
            audio::peaks::request_peaks,
            audio::peaks::get_peaks,
            audio::peaks::clear_peaks_cache,
            audio::player::player_play,
            audio::player::player_toggle,
            audio::player::player_seek,
            audio::player::player_stop,
            audio::player::player_set_volume,
            audio::player::list_audio_devices,
            audio::player::set_audio_device,
            session::expand_paths,
            session::session_load,
            session::session_save,
            session::session_close,
            export::pick_export_directory,
            export::export_set,
        ])
        .events(collect_events![
            library::LibraryMetaEvent,
            library::LibraryChangedEvent,
            audio::Peaks,
            audio::PeaksErrorEvent,
            audio::PlayerStateEvent,
            audio::PlayerEndedEvent,
            audio::DeviceLostEvent,
            session::SessionCloseRequested,
        ])
}

/// Экспорт TS-биндингов. Только из каталога проекта (в debug-сборке и тестах),
/// чтобы не создавать папки на чужой машине.
#[cfg(any(debug_assertions, test))]
fn export_ts(builder: &Builder<tauri::Wry>) -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    if !manifest_dir.is_dir() {
        return Ok(());
    }
    let path = manifest_dir.join("../src/ipc/bindings.ts");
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
        .plugin(
            // Без VISIBLE: плагин не показывает окно сам, это делает window_guard (UI-05).
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(StateFlags::all() - StateFlags::VISIBLE)
                .build(),
        )
        // Понадобится команде `pick_library_root` на этапе 2 (SPEC §8.2).
        .plugin(tauri_plugin_dialog::init())
        .manage(library::LibraryState::new())
        // D-18: новая загрузка страницы главного окна (в том числе перезагрузка) — новая сессия UI.
        // Останавливаем сканирование, теги, слежение и опрос, счётчик `scan_id` обнуляется;
        // плеер останавливается, устройство — системное, очереди пиков очищаются.
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Started && webview.label() == "main" {
                webview.state::<library::LibraryState>().reset();
                audio::reset(webview.app_handle());
            }
        })
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app)?;
            audio::init(app.handle());
            // Окно в конфиге скрыто; после восстановления состояния проверяем
            // положение относительно мониторов и показываем (UI-05).
            window_guard::ensure_main_visible(app);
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
