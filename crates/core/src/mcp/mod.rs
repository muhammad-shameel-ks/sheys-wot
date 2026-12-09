//! Model Context Protocol support: configured servers become tools a wot can call.

pub mod client;
pub mod config;
pub mod hub;
pub mod manage;
pub mod tool;

/// Identity of a tool list, to notice changes (names, descriptions and schemas all count).
pub fn hash_defs(defs: &[hub::ToolDef]) -> String {
    if defs.is_empty() {
        return String::new();
    }
    let mut buf = String::new();
    for d in defs {
        buf.push_str(&d.name);
        buf.push('\u{1f}');
        buf.push_str(&d.description);
        buf.push('\u{1f}');
        buf.push_str(&d.schema.to_string());
        buf.push('\u{1f}');
        buf.push(if d.read_only { 'r' } else { 'w' });
        buf.push('\u{1e}');
    }
    format!("{:016x}", xxhash_rust::xxh64::xxh64(buf.as_bytes(), 0))
}
pub mod oauth;
