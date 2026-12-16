//! Строка меню macOS (SES-07). На Windows строки меню нет: те же пункты — в кнопке «Файл» UI.

use serde::Serialize;
use specta::Type;

/// Пункт меню «Файл», выбранный в системной строке меню; UI выполняет действие сам.
#[derive(Debug, Clone, Copy, Serialize, Type)]
#[serde(rename_all = "camelCase")]
// На Windows строки меню нет: варианты создаются только на macOS, тип нужен биндингам.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum MenuAction {
    SaveCopy,
    Import,
    Reveal,
}

#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "menu:action")]
pub struct MenuActionEvent {
    pub action: MenuAction,
}

#[cfg(target_os = "macos")]
pub fn install(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
    use tauri_specta::Event;

    let handle = app.handle();
    let app_menu = SubmenuBuilder::new(handle, "DJ Set Builder")
        .about(None)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;
    let file = SubmenuBuilder::new(handle, "Файл")
        .item(
            &MenuItemBuilder::with_id("session.saveCopy", "Сохранить копию сессии…")
                .build(handle)?,
        )
        .item(
            &MenuItemBuilder::with_id("session.import", "Загрузить сессию из файла…")
                .build(handle)?,
        )
        .separator()
        .item(&MenuItemBuilder::with_id("session.reveal", "Показать файл сессии").build(handle)?)
        .separator()
        .item(&PredefinedMenuItem::close_window(
            handle,
            Some("Закрыть окно"),
        )?)
        .build()?;
    let edit = SubmenuBuilder::new(handle, "Правка")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let window = SubmenuBuilder::new(handle, "Окно")
        .minimize()
        .maximize()
        .separator()
        .fullscreen()
        .build()?;
    let menu = MenuBuilder::new(handle)
        .items(&[&app_menu, &file, &edit, &window])
        .build()?;
    app.set_menu(menu)?;
    app.on_menu_event(|app, event| {
        let action = match event.id().as_ref() {
            "session.saveCopy" => MenuAction::SaveCopy,
            "session.import" => MenuAction::Import,
            "session.reveal" => MenuAction::Reveal,
            _ => return,
        };
        if let Err(err) = (MenuActionEvent { action }).emit(app) {
            eprintln!("не удалось передать пункт меню: {err}");
        }
    });
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn install(_app: &tauri::App) -> tauri::Result<()> {
    Ok(())
}
