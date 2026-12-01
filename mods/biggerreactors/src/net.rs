//! What screens with text in them send.

use std::sync::{Arc, Mutex};

use mod_api::*;

use crate::util::*;
use crate::{nbt, ports};

const ID: &str = "biggerreactors:edit";

pub fn register(r: &mut dyn Registrar) {
    r.payload_handlers().registrar("1").play_to_server(PayloadId(ID.into()), Arc::new(Server));
}

struct Server;

fn number(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_digit() || *c == '.').take(16).collect()
}

impl IPayloadHandler for Server {
    fn handle(&self, payload: PayloadBytes, cx: &mut dyn IPayloadContext) -> Result<(), PayloadHandleError> {
        let Some(c) = nbt::from_bytes(&payload.0) else { return Ok(()) };
        let Some(Tag::IntArray(at)) = nbt::get(&c, "pos").cloned() else { return Ok(()) };
        let [x, y, z] = at[..] else { return Ok(()) };
        let p = [x, y, z];
        let fail = |e: String| PayloadHandleError::Failed(e);
        let player = cx.player().map_err(|e| fail(format!("{e:?}")))?;
        let host = cx.server_host().map_err(|e| fail(format!("{e:?}")))?;
        let Some(level) = player.level(host) else { return Ok(()) };
        // Only of the menu the player has open.
        let Some(viewers) = host.block_entity(level, p).and_then(|e| e.viewers(host)) else { return Ok(()) };
        if !viewers.iter().any(|v| v.uuid() == player.uuid()) {
            return Ok(());
        }
        let mut new = Compound::new();
        match (block_id(host, level, p).as_deref().map(own), nbt::string(&c, "name")) {
            (Some("reactor_control_rod"), Some(name)) => {
                nbt::put(&mut new, "name", nbt::text(&name.chars().take(32).collect::<String>()));
            }
            (Some("reactor_redstone_port"), None) => {
                let tab = nbt::long(&c, "tab").clamp(0, 8);
                let trigger = Tag::Byte(i8::from(nbt::flag(&c, "trigger")));
                nbt::put(&mut new, "settingId", Tag::Int(tab as i32));
                nbt::put(&mut new, if tab < 3 { "triggerPulseOrSignal" } else { "triggerAboveOrBelow" }, trigger);
                nbt::put(&mut new, "mode", Tag::Int(nbt::long(&c, "mode").clamp(0, 2) as i32));
                nbt::put(&mut new, "mainBuffer", nbt::text(&number(&nbt::string(&c, "a").unwrap_or_default())));
                nbt::put(&mut new, "secondBuffer", nbt::text(&number(&nbt::string(&c, "b").unwrap_or_default())));
            }
            _ => return Ok(()),
        }
        merge(host, level, p, new);
        ports::show(host, level, p, Compound::new());
        Ok(())
    }
}

/// Screens cannot send; the next client tick does.
static LATER: Mutex<Vec<Compound>> = Mutex::new(Vec::new());

pub fn send(host: &mut dyn ClientHost) {
    for c in std::mem::take(&mut *LATER.lock().unwrap()) {
        if let Err(e) = host.send_payload_to_server(&PayloadId(ID.into()), PayloadBytes(nbt::to_bytes(&c))) {
            eprintln!("biggerreactors: {e:?}");
        }
    }
}
fn later(p: Pos, mut c: Compound) {
    nbt::put(&mut c, "pos", Tag::IntArray(p.to_vec()));
    LATER.lock().unwrap().push(c);
}
pub fn send_name(p: Pos, name: &str) {
    let mut c = Compound::new();
    nbt::put(&mut c, "name", nbt::text(name));
    later(p, c);
}
pub fn send_redstone(p: Pos, tab: i32, trigger: bool, mode: i32, a: &str, b: &str) {
    let mut c = Compound::new();
    nbt::put(&mut c, "tab", Tag::Int(tab));
    nbt::put(&mut c, "trigger", Tag::Byte(i8::from(trigger)));
    nbt::put(&mut c, "mode", Tag::Int(mode));
    nbt::put(&mut c, "a", nbt::text(a));
    nbt::put(&mut c, "b", nbt::text(b));
    later(p, c);
}
