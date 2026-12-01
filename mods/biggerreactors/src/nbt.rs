//! NBT by plain names, and its binary form.

use mod_api::{Compound, Tag};

pub fn put(c: &mut Compound, key: &str, tag: Tag) {
    c.insert(key.into(), tag);
}
pub fn get<'a>(c: &'a Compound, key: &str) -> Option<&'a Tag> {
    c.get(&key.into())
}
pub fn text(s: &str) -> Tag {
    Tag::String(s.into())
}
pub fn num(c: &Compound, key: &str) -> Option<i64> {
    match get(c, key)? {
        Tag::Byte(v) => Some(i64::from(*v)),
        Tag::Short(v) => Some(i64::from(*v)),
        Tag::Int(v) => Some(i64::from(*v)),
        Tag::Long(v) => Some(*v),
        _ => None,
    }
}
pub fn string(c: &Compound, key: &str) -> Option<String> {
    if let Tag::String(s) = get(c, key)? { Some(s.to_string_lossy()) } else { None }
}
pub fn compound<'a>(c: &'a Compound, key: &str) -> Option<&'a Compound> {
    if let Tag::Compound(v) = get(c, key)? { Some(v) } else { None }
}
pub fn list<'a>(c: &'a Compound, key: &str) -> Vec<&'a Compound> {
    match get(c, key) {
        Some(Tag::List(l)) => l.iter().filter_map(|t| if let Tag::Compound(c) = t { Some(c) } else { None }).collect(),
        _ => Vec::new(),
    }
}

pub fn to_bytes(c: &Compound) -> Vec<u8> {
    Tag::Compound(c.clone()).to_network_bytes().unwrap_or_default()
}

pub fn from_bytes(b: &[u8]) -> Option<Compound> {
    match Tag::from_network_bytes(b, None) {
        Ok((Tag::Compound(c), _)) => Some(c),
        _ => None,
    }
}

pub fn double(c: &Compound, key: &str) -> f64 {
    match get(c, key) {
        Some(Tag::Double(v)) => f64::from_bits(*v),
        _ => 0.0,
    }
}
pub fn put_double(c: &mut Compound, key: &str, v: f64) {
    put(c, key, Tag::Double(v.to_bits()));
}
pub fn long(c: &Compound, key: &str) -> i64 {
    num(c, key).unwrap_or(0)
}
pub fn flag(c: &Compound, key: &str) -> bool {
    num(c, key).unwrap_or(0) != 0
}
