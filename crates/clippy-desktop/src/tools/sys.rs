//! `processes`, `process` and `system`.

use super::*;
use crate::private;
use crate::win;

pub fn processes(_ctx: &mut Ctx, a: &Value) -> R {
    Ok(Res::text(crate::procs::list(a).to_string()))
}

/// `process`: its windows are those on the desktop the call works on (the hidden desktop, or
/// the owner's with desktop=real); windows elsewhere are counted with where they are, never
/// titled (a title is screen content: a mail subject, a document's name).
pub fn process(_ctx: &mut Ctx, a: &Value) -> R {
    let pid = arg_i64(a, "pid").ok_or("give pid")? as u32;
    let p = private::scan();
    let wins = win::list(true, &p);
    let mut o = crate::procs::detail(pid, &wins)?;
    let away = win::windows_elsewhere(pid);
    if !away.is_empty() {
        o["windows_elsewhere"] = json!(away);
    }
    Ok(Res::text(o.to_string()))
}

pub fn system(_ctx: &mut Ctx, _a: &Value) -> R {
    let mut s = crate::procs::system();
    let mons: Vec<Value> = win::monitors().iter().map(|m| json!({"index": m.index, "rect": m.rect.json(), "work_area": m.work.json(), "scale": m.scale, "primary": m.primary, "name": m.name})).collect();
    s["monitors"] = json!(mons);
    Ok(Res::text(s.to_string()))
}
