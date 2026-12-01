//! Every dank's contents, by frequency (`CDankSavedData`, `MaxId`): kept for the whole world, saved in
//! its `data/dankstorage.dat`.
//!
//! Machines move items in transactions that can be rolled back. Each change made inside one is logged
//! with a number, and the same number is written to an attachment on the level, which the game rolls
//! back itself: a logged change newer than the attachment says was undone, and is undone here too.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use mod_api::{AttachmentDescriptor, AttachmentKey, Compound, Holder, Host, ItemStack, Registrar, ServerHost, Tag};

use crate::nbt;

/// `DankStats`: slots and stack limit, by tier.
pub const SLOTS: [usize; 8] = [0, 9, 18, 27, 36, 45, 54, 81];
pub const LIMITS: [u32; 8] = [0, 256, 1024, 4096, 16384, 65536, 262_144, i32::MAX as u32];
const NAMES: [&str; 8] = ["zero", "one", "two", "three", "four", "five", "six", "seven"];

/// One slot's items: `kind` has a count of one.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub kind: ItemStack,
    pub count: u32,
}

impl Stack {
    pub fn new(stack: &ItemStack, count: u32) -> Self {
        let mut kind = stack.clone();
        let _ = kind.set_count(1);
        Self { kind, count }
    }
    /// Up to `n` of it as a stack.
    pub fn take(&self, n: u32) -> Option<ItemStack> {
        let mut s = self.kind.clone();
        (n > 0 && s.set_count(n.min(self.count)).is_ok()).then_some(s)
    }
    pub fn is(&self, stack: &ItemStack) -> bool {
        self.kind.same_components(stack) && self.kind.same_item(stack)
    }
}

#[derive(Clone, Debug)]
pub struct Dank {
    pub tier: usize,
    pub slots: Vec<Option<Stack>>,
    pub ghosts: Vec<Option<ItemStack>>,
    pub locked: bool,
    pub text_color: i32,
    /// Slots saved with items the game does not know now; kept until it does.
    lost: Vec<(usize, Compound)>,
    /// Counts changes, for what is sent to open menus.
    pub rev: u64,
}

impl Dank {
    fn new(tier: usize) -> Self {
        Self { tier, slots: vec![None; SLOTS[tier]], ghosts: vec![None; SLOTS[tier]], locked: true, text_color: -1, lost: Vec::new(), rev: 0 }
    }
    pub fn limit(&self) -> u32 {
        LIMITS[self.tier]
    }
    /// `setTo`: bigger keeps everything; smaller drops what no longer fits.
    pub fn set_tier(&mut self, tier: usize) {
        self.tier = tier;
        self.slots.resize(SLOTS[tier], None);
        self.ghosts.resize(SLOTS[tier], None);
    }

    fn read(host: &dyn Host, c: &Compound) -> Option<Self> {
        let name = nbt::string(c, "DankStats")?;
        let tier = NAMES.iter().position(|n| *n == name).filter(|t| *t > 0)?;
        let mut d = Self::new(tier);
        d.locked = nbt::num(c, "locked").unwrap_or(0) != 0;
        for t in nbt::list(c, "Items") {
            let slot = nbt::num(t, "Slot").unwrap_or(-1) as usize;
            if slot >= d.slots.len() {
                continue;
            }
            let count = nbt::num(t, "ExtendedCount").or_else(|| nbt::num(t, "count")).unwrap_or(1).clamp(1, i64::from(i32::MAX)) as u32;
            match read_kind(host, t) {
                Some(kind) => d.slots[slot] = Some(Stack { kind, count }),
                None => d.lost.push((slot, t.clone())),
            }
        }
        for t in nbt::list(c, "GhostItems") {
            let slot = nbt::num(t, "Slot").unwrap_or(-1) as usize;
            if slot < d.ghosts.len() {
                d.ghosts[slot] = read_kind(host, t);
            }
        }
        Some(d)
    }

    fn write(&self, host: &dyn Host) -> Compound {
        let mut items = Vec::new();
        for (i, s) in self.slots.iter().enumerate() {
            if let Some(s) = s
                && let Some(mut c) = s.kind.to_nbt(host)
            {
                nbt::put(&mut c, "Slot", Tag::Int(i as i32));
                nbt::put(&mut c, "ExtendedCount", Tag::Int(s.count.min(i32::MAX as u32) as i32));
                items.push(Tag::Compound(c));
            }
        }
        for (slot, c) in &self.lost {
            if self.slots.get(*slot).is_none_or(Option::is_none) {
                items.push(Tag::Compound(c.clone()));
            }
        }
        let mut ghosts = Vec::new();
        for (i, g) in self.ghosts.iter().enumerate() {
            if let Some(mut c) = g.as_ref().and_then(|g| g.to_nbt(host)) {
                nbt::put(&mut c, "Slot", Tag::Int(i as i32));
                ghosts.push(Tag::Compound(c));
            }
        }
        let mut c = Compound::new();
        nbt::put(&mut c, "Items", Tag::List(items));
        nbt::put(&mut c, "GhostItems", Tag::List(ghosts));
        nbt::put(&mut c, "DankStats", nbt::text(NAMES[self.tier]));
        nbt::put(&mut c, "locked", Tag::Byte(i8::from(self.locked)));
        c
    }
}

fn read_kind(host: &dyn Host, c: &Compound) -> Option<ItemStack> {
    let mut plain = c.clone();
    for k in ["Slot", "ExtendedCount"] {
        plain.remove(&k.into());
    }
    nbt::put(&mut plain, "count", Tag::Int(1));
    ItemStack::from_nbt(host, &plain)
}

/// A slot as it was before a change.
struct Undo {
    seq: i64,
    dimension: String,
    freq: i32,
    slot: usize,
    before: Option<Stack>,
}

#[derive(Default)]
pub struct Store {
    pub danks: BTreeMap<i32, Dank>,
    pub max_id: i32,
    path: Option<PathBuf>,
    dirty: bool,
    log: Vec<Undo>,
    seq: i64,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);
static MARK: OnceLock<AttachmentKey<i64>> = OnceLock::new();

pub fn register(r: &mut dyn Registrar) {
    match r.register_attachment_type(AttachmentDescriptor::new("dankstorage:moved", || 0i64)) {
        Ok(key) => {
            let _ = MARK.set(key);
        }
        Err(e) => eprintln!("dankstorage: the transfer mark was refused: {e:?}"),
    }
}

fn lock() -> MutexGuard<'static, Option<Store>> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

fn mark(host: &mut dyn ServerHost) -> i64 {
    MARK.get().and_then(|k| k.get_existing(host, Holder::Level, |v| v.copied()).ok().flatten()).unwrap_or(0)
}

/// Undoes what the game rolled back since the last look.
fn settle(host: &mut dyn ServerHost) {
    let dimension = {
        let guard = lock();
        let Some(s) = guard.as_ref().filter(|s| !s.log.is_empty()) else { return };
        s.log[0].dimension.clone()
    };
    // A transaction stays in its level; with the log of another level, that one has ended.
    let here = host.dimension() == dimension;
    let now = if here { mark(host) } else { i64::MAX };
    let open = host.transaction_lifecycle() != mod_api::TransactionLifecycle::None;
    let mut guard = lock();
    let Some(s) = guard.as_mut() else { return };
    while s.log.last().is_some_and(|u| u.seq > now) {
        if let Some(u) = s.log.pop()
            && let Some(d) = s.danks.get_mut(&u.freq)
            && let Some(slot) = d.slots.get_mut(u.slot)
        {
            *slot = u.before;
            d.rev += 1;
        }
    }
    if here && !open {
        s.log.clear();
    }
}

/// Reads or changes the store, outside transactions. The host must not be used inside `f`.
pub fn with<R>(host: &mut dyn ServerHost, f: impl FnOnce(&mut Store) -> R) -> Option<R> {
    settle(host);
    load(host);
    let mut guard = lock();
    guard.as_mut().map(f)
}

/// Reads one dank.
pub fn read<R>(host: &mut dyn ServerHost, freq: i32, f: impl FnOnce(&Dank) -> R) -> Option<R> {
    with(host, |s| s.danks.get(&freq).map(f)).flatten()
}

/// Changes one dank, outside transactions.
pub fn edit<R>(host: &mut dyn ServerHost, freq: i32, f: impl FnOnce(&mut Dank) -> R) -> Option<R> {
    with(host, |s| {
        s.dirty = true;
        s.danks.get_mut(&freq).map(|d| {
            d.rev += 1;
            f(d)
        })
    })
    .flatten()
}

/// Sets one slot in the open transaction.
pub fn set_in_transaction(host: &mut dyn ServerHost, freq: i32, slot: usize, stack: Option<Stack>) -> bool {
    settle(host);
    let dimension = host.dimension().to_owned();
    let seq = {
        let mut guard = lock();
        let Some(s) = guard.as_mut() else { return false };
        if s.log.first().is_some_and(|u| u.dimension != dimension) {
            s.log.clear();
        }
        s.seq += 1;
        s.seq
    };
    let marked = MARK.get().is_some_and(|k| k.set(host, Holder::Level, seq).is_ok());
    if !marked {
        return false;
    }
    let mut guard = lock();
    let Some(s) = guard.as_mut() else { return false };
    let Some(d) = s.danks.get_mut(&freq) else { return false };
    let Some(place) = d.slots.get_mut(slot) else { return false };
    let before = std::mem::replace(place, stack);
    d.rev += 1;
    s.log.push(Undo { seq, dimension, freq, slot, before });
    s.dirty = true;
    true
}

impl Store {
    pub fn next_id(&mut self) -> i32 {
        let id = self.max_id;
        self.max_id += 1;
        self.dirty = true;
        id
    }
    /// The dank at `freq`, made with `tier` if there is none yet.
    pub fn ensure(&mut self, freq: i32, tier: usize) -> &mut Dank {
        if !self.danks.contains_key(&freq) {
            self.dirty = true;
            self.max_id = self.max_id.max(freq + 1);
        }
        self.danks.entry(freq).or_insert_with(|| Dank::new(tier))
    }
}

// ---- Disk

/// Reads the world's danks, once; a file that cannot be read is kept aside and never overwritten.
pub fn load(host: &mut dyn ServerHost) {
    if lock().is_some() {
        return;
    }
    let Some(path) = host.world_dir().map(|d| d.join("data").join("dankstorage.dat")) else { return };
    let mut store = Store { path: Some(path.clone()), ..Store::default() };
    match std::fs::read(&path) {
        Ok(bytes) => match nbt::from_bytes(&bytes) {
            Some(root) => {
                store.max_id = nbt::num(&root, "max_id").unwrap_or(0) as i32;
                for c in nbt::list(&root, "danks") {
                    let Some(freq) = nbt::num(c, "frequency") else { continue };
                    if let Some(d) = Dank::read(host, c) {
                        store.max_id = store.max_id.max(freq as i32 + 1);
                        store.danks.insert(freq as i32, d);
                    }
                }
            }
            None => {
                eprintln!("dankstorage: {} could not be read; it is kept as dankstorage.dat.broken", path.display());
                let _ = std::fs::copy(&path, path.with_extension("dat.broken"));
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            // Saving now could replace contents that are only unreadable for the moment.
            eprintln!("dankstorage: {} could not be opened ({e}); danks will not be saved", path.display());
            store.path = None;
        }
    }
    *lock() = Some(store);
}

pub fn save(host: &mut dyn ServerHost) {
    settle(host);
    let (path, danks, max_id) = {
        let mut guard = lock();
        let Some(s) = guard.as_mut().filter(|s| s.dirty) else { return };
        let Some(path) = s.path.clone() else { return };
        s.dirty = false;
        (path, s.danks.clone(), s.max_id)
    };
    let mut list = Vec::new();
    for (freq, d) in &danks {
        let mut c = d.write(host);
        nbt::put(&mut c, "frequency", Tag::Int(*freq));
        list.push(Tag::Compound(c));
    }
    let mut root = Compound::new();
    nbt::put(&mut root, "max_id", Tag::Int(max_id));
    nbt::put(&mut root, "danks", Tag::List(list));
    if let Err(e) = write_file(&path, &nbt::to_bytes(&root)) {
        eprintln!("dankstorage: {} was not saved: {e}", path.display());
        if let Some(s) = lock().as_mut() {
            s.dirty = true;
        }
    }
}

/// Writes a new file, then puts it in the old one's place, which is kept as `.dat_old`.
fn write_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("dat_new");
    let mut f = std::fs::File::create(&temp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    if path.exists() {
        let _ = std::fs::copy(path, path.with_extension("dat_old"));
    }
    std::fs::rename(temp, path)
}

pub fn unload() {
    *lock() = None;
}

/// A dank's comparator signal, as last settled.
pub fn redstone(freq: i32) -> i32 {
    lock().as_ref().and_then(|s| s.danks.get(&freq)).map_or(0, Dank::redstone)
}
