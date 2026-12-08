use super::hyprland_runtime::lua_string;
use super::hyprland_window_id::normalize_window_id;

pub fn focus_window(id: &str, lua: bool) -> Option<String> {
    let target = format!("address:0x{}", normalize_window_id(id)?);
    Some(if lua {
        format!(
            "dispatch hl.dsp.focus({{window = {}}})",
            lua_string(&target)
        )
    } else {
        format!("dispatch focuswindow {target}")
    })
}

pub fn raise_window(id: &str, lua: bool) -> Option<String> {
    let target = format!("address:0x{}", normalize_window_id(id)?);
    Some(if lua {
        format!(
            "dispatch hl.dsp.window.alter_zorder({{mode = \"top\", window = {}}})",
            lua_string(&target)
        )
    } else {
        format!("dispatch alterzorder top,{target}")
    })
}

pub fn close_window(id: &str, lua: bool) -> Option<String> {
    let target = format!("address:0x{}", normalize_window_id(id)?);
    Some(if lua {
        format!(
            "dispatch hl.dsp.window.close({{ window = {} }})",
            lua_string(&target)
        )
    } else {
        format!("dispatch closewindow {target}")
    })
}
