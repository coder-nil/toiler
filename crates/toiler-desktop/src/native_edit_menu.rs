//! macOS 的默认编辑菜单会先消费快捷键，但 Monaco 的选区和撤销栈不在原生输入层。

use objc2::{sel, MainThreadMarker};
use objc2_app_kit::NSApplication;
use tauri::menu::{Menu, MenuEvent, MenuItem, MenuItemKind};
use tauri::{AppHandle, Manager, Wry};

const UNDO_ID: &str = "toiler.edit.undo";
const REDO_ID: &str = "toiler.edit.redo";
const SELECT_ALL_ID: &str = "toiler.edit.select-all";

pub fn build(app: &AppHandle<Wry>) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::default(app)?;
    for item in menu.items()? {
        let MenuItemKind::Submenu(edit) = item else {
            continue;
        };
        if edit.text()? != "Edit" {
            continue;
        }
        // 保留默认 Edit 中间的分隔线、剪切、复制和粘贴；全选在默认菜单的末项。
        let undo = MenuItem::with_id(app, UNDO_ID, "Undo", true, Some("Cmd+Z"))?;
        let redo = MenuItem::with_id(app, REDO_ID, "Redo", true, Some("Cmd+Shift+Z"))?;
        let select_all = MenuItem::with_id(app, SELECT_ALL_ID, "Select All", true, Some("Cmd+A"))?;
        edit.remove_at(6)?;
        edit.remove_at(1)?;
        edit.remove_at(0)?;
        edit.insert_items(&[&undo, &redo], 0)?;
        edit.append(&select_all)?;
        return Ok(menu);
    }
    tracing::warn!("默认菜单未找到 Edit，保留原生编辑菜单");
    Ok(menu)
}

pub fn handle(app: &AppHandle<Wry>, event: MenuEvent) {
    let (event_name, action) = match event.id().as_ref() {
        UNDO_ID => ("toiler:editor-history", "undo"),
        REDO_ID => ("toiler:editor-history", "redo"),
        SELECT_ALL_ID => ("toiler:editor-select-all", "select-all"),
        _ => return,
    };
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    // 只有 Monaco 接管时才跳过原生响应链；普通输入框继续交给 AppKit。
    let script = format!(
        "window.dispatchEvent(new CustomEvent('{event_name}', \
         {{ cancelable: true, detail: '{action}' }}));"
    );
    let target = window.clone();
    if let Err(error) = window.eval_with_callback(script, move |unhandled| {
        if unhandled != "true" {
            return;
        }
        let target = target.clone();
        let _ = window_fallback(target, action);
    }) {
        tracing::warn!("转发编辑菜单命令失败：{error}");
    }
}

fn window_fallback(window: tauri::WebviewWindow<Wry>, action: &str) -> tauri::Result<()> {
    let target = window.clone();
    let selector = match action {
        "undo" => sel!(undo:),
        "redo" => sel!(redo:),
        "select-all" => sel!(selectAll:),
        _ => return Ok(()),
    };
    window.run_on_main_thread(move || {
        if !target.is_focused().unwrap_or(false) {
            return;
        }
        if let Some(main) = MainThreadMarker::new() {
            // 与 Tauri 默认菜单相同的 action 和 nil target，让 AppKit 自己找第一响应者。
            unsafe {
                NSApplication::sharedApplication(main).sendAction_to_from(selector, None, None)
            };
        }
    })
}
