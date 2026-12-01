//! What client and server say to each other.

use std::sync::Arc;

use mod_api::*;

use crate::{bag, menu, nbt, store};

const TO_SERVER: &str = "dankstorage:act";
const TO_CLIENT: &str = "dankstorage:show";

pub fn register(r: &mut dyn Registrar) {
    r.payload_handlers().registrar("1").play_to_server(PayloadId(TO_SERVER.into()), Arc::new(Server)).play_to_client(PayloadId(TO_CLIENT.into()), Some(Arc::new(Client)));
}

struct Server;

/// What a player asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    TogglePickup,
    ToggleUse,
    Pick,
    Scroll(bool),
    LockSlot(u8),
    Frequency(i32, bool),
    Contents(i32),
}

impl Act {
    fn encode(self) -> Vec<u8> {
        let (kind, number, flag) = match self {
            Self::TogglePickup => (0u8, 0, false),
            Self::ToggleUse => (1, 0, false),
            Self::Pick => (2, 0, false),
            Self::Scroll(right) => (3, 0, right),
            Self::LockSlot(slot) => (4, i32::from(slot), false),
            Self::Frequency(f, set) => (5, f, set),
            Self::Contents(f) => (6, f, false),
        };
        let mut out = vec![kind];
        out.extend_from_slice(&number.to_be_bytes());
        out.push(u8::from(flag));
        out
    }
    fn decode(b: &[u8]) -> Option<Self> {
        let [kind, a, c, d, e, flag] = *b else { return None };
        let n = i32::from_be_bytes([a, c, d, e]);
        Some(match kind {
            0 => Self::TogglePickup,
            1 => Self::ToggleUse,
            2 => Self::Pick,
            3 => Self::Scroll(flag != 0),
            4 => Self::LockSlot(u8::try_from(n).ok()?),
            5 => Self::Frequency(n, flag != 0),
            6 => Self::Contents(n),
            _ => return None,
        })
    }
}

impl IPayloadHandler for Server {
    fn handle(&self, payload: PayloadBytes, cx: &mut dyn IPayloadContext) -> Result<(), PayloadHandleError> {
        let Some(act) = Act::decode(&payload.0) else { return Ok(()) };
        let fail = |e: String| PayloadHandleError::Failed(e);
        let player = cx.player().map_err(|e| fail(format!("{e:?}")))?;
        let host = cx.server_host().map_err(|e| fail(format!("{e:?}")))?;
        match act {
            Act::TogglePickup => bag::cycle(host, player, true),
            Act::ToggleUse => bag::cycle(host, player, false),
            Act::Pick => bag::pick(host, player),
            Act::Scroll(right) => bag::scroll(host, player, right),
            Act::LockSlot(slot) => menu::lock_slot(host, player, usize::from(slot)),
            Act::Frequency(f, set) => menu::frequency(host, player, f, set),
            Act::Contents(f) => {
                // Only of a dank the player carries: upstream told anyone anything.
                let carried = (0..41).any(|slot| bag::at(host, &ItemPlace::PlayerSlot { player: player.uuid(), slot }).is_some_and(|s| bag::Settings::of(&s).freq() == Some(f)));
                if carried && let Some(d) = store::read(host, f, Clone::clone) {
                    let c = show(host, 1, f, &d);
                    send(host, player, &c);
                }
            }
        }
        Ok(())
    }
}

pub fn ask(host: &mut dyn ClientHost, act: Act) {
    if let Err(e) = host.send_payload_to_server(&PayloadId(TO_SERVER.into()), PayloadBytes(act.encode())) {
        eprintln!("dankstorage: {e:?}");
    }
}

/// Kinds and counts by slot, and the ghosts: kind 0 is a menu's, by window; 1 a dank's, by frequency.
fn show(host: &dyn Host, kind: i8, id: i32, d: &store::Dank) -> Compound {
    let mut slots = Vec::new();
    for (i, s) in d.slots.iter().enumerate() {
        if let Some(s) = s
            && let Some(mut c) = if kind == 1 { s.kind.to_nbt(host) } else { Some(Compound::new()) }
        {
            nbt::put(&mut c, "Slot", Tag::Int(i as i32));
            nbt::put(&mut c, "Amount", Tag::Int(s.count.min(i32::MAX as u32) as i32));
            slots.push(Tag::Compound(c));
        }
    }
    let mut ghosts = Vec::new();
    if kind == 0 {
        for (i, g) in d.ghosts.iter().enumerate() {
            if let Some(mut c) = g.as_ref().and_then(|g| g.to_nbt(host)) {
                nbt::put(&mut c, "Slot", Tag::Int(i as i32));
                ghosts.push(Tag::Compound(c));
            }
        }
    }
    let mut c = Compound::new();
    nbt::put(&mut c, "kind", Tag::Byte(kind));
    nbt::put(&mut c, "id", Tag::Int(id));
    nbt::put(&mut c, "size", Tag::Int(d.slots.len() as i32));
    nbt::put(&mut c, "slots", Tag::List(slots));
    nbt::put(&mut c, "ghosts", Tag::List(ghosts));
    c
}

fn send(host: &mut dyn ServerHost, player: PlayerRef, c: &Compound) {
    if let Err(e) = player.send_payload(host, &PayloadId(TO_CLIENT.into()), PayloadBytes(nbt::to_bytes(c))) {
        eprintln!("dankstorage: {e:?}");
    }
}

pub fn send_contents(host: &mut dyn ServerHost, player: PlayerRef, window: i32, d: &store::Dank) {
    let c = show(host, 0, window, d);
    send(host, player, &c);
}

/// `S2CSyncSelectedDankItemPacket`.
pub fn send_selected(host: &mut dyn ServerHost, player: PlayerRef, selected: Option<&store::Stack>) {
    let mut c = Compound::new();
    nbt::put(&mut c, "kind", Tag::Byte(2));
    if let Some(s) = selected
        && let Some(k) = s.kind.to_nbt(host)
    {
        nbt::put(&mut c, "item", Tag::Compound(k));
        nbt::put(&mut c, "Amount", Tag::Int(s.count.min(i32::MAX as u32) as i32));
    }
    send(host, player, &c);
}

struct Client;

impl IPayloadHandler for Client {
    fn handle(&self, payload: PayloadBytes, cx: &mut dyn IPayloadContext) -> Result<(), PayloadHandleError> {
        if let Some(c) = nbt::from_bytes(&payload.0)
            && let Ok(host) = cx.client_host()
        {
            crate::client::received(host, &c);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Act;

    #[test]
    fn acts_survive_the_wire() {
        for a in [Act::TogglePickup, Act::ToggleUse, Act::Pick, Act::Scroll(true), Act::LockSlot(80), Act::Frequency(-1, false), Act::Contents(7)] {
            assert_eq!(Act::decode(&a.encode()), Some(a));
        }
        assert_eq!(Act::decode(&[1]), None);
    }
}
