//! `/dankstorage`. Upstream's set_tier, lock and unlock always failed in 16; here they work.

use mod_api::*;

use crate::{bag, store};

fn failed(key: &str) -> Box<Text> {
    Text::translate(format!("dankstorage.command.{key}"), Vec::new()).into()
}

fn number(c: &CommandInvocation, name: &str) -> i32 {
    match c.argument(name) {
        Some(CommandArgumentValue::Integer(n)) => *n,
        _ => -1,
    }
}

type Ran = Result<i32, Box<Text>>;

fn on_dank(host: &mut dyn ServerHost, c: &CommandInvocation, key: &str, f: impl FnOnce(&mut store::Dank)) -> Ran {
    store::edit(host, number(c, "frequency"), f).map(|()| 1).ok_or_else(|| failed(&format!("{key}.invalid_id")))
}

pub fn register(event: &mut RegisterCommandsEvent<'_>) {
    type Run = fn(&mut dyn ServerHost, &CommandInvocation) -> Ran;
    let mut add = |usage: &str, level: u8, run: Run| {
        event.commands.push(Command::op(usage, level).executes(move |host: &mut dyn ServerHost, _: &CommandSource, c: &CommandInvocation| run(host, c)));
    };
    add("dankstorage clear <frequency:integer(0,)>", 3, |host, c| {
        on_dank(host, c, "clear_id", |d| {
            d.slots.fill(None);
            d.ghosts.fill(None);
        })
    });
    add("dankstorage set_tier <frequency:integer(0,)> <tier:integer(1,7)>", 3, |host, c| {
        let tier = number(c, "tier").clamp(1, 7) as usize;
        on_dank(host, c, "set_tier", |d| d.set_tier(tier))
    });
    add("dankstorage lock <frequency:integer(0,)>", 3, |host, c| on_dank(host, c, "lock", |d| d.locked = true));
    add("dankstorage unlock <frequency:integer(0,)>", 3, |host, c| on_dank(host, c, "unlock", |d| d.locked = false));
    add("dankstorage reset_frequency", 0, |host, c| {
        let player = c.player().ok_or_else(|| failed("reset_frequency.not_a_dank"))?;
        let place = bag::place(player.uuid(), Hand::Main);
        let dank = bag::at(host, &place).filter(|s| bag::tier_of(host, s).is_some());
        if dank.is_some() && bag::edit_custom(host, &place, Compound::new()) { Ok(1) } else { Err(failed("reset_frequency.not_a_dank")) }
    });
}
