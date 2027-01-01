//! Floorplans as files: JSON with the version of the format. Files from older versions are upgraded
//! when they are read, and those from newer ones are refused, rather than losing what is new in them.
//!
//! After changing anything about how a `Floorplan` is saved, except for new kinds of things: add 1 to
//! `VERSION`, and a function to the end of `UPGRADES` that turns the previous version into the new one.
//! Also add a file of the previous version to the tests. Never change upgrades that already exist.

use serde::Serialize;
use serde_json::{Value, json};

use crate::Floorplan;

const VERSION: usize = 5;

type Upgrade = fn(&mut Value) -> Result<(), String>;

/// The first one goes from version 1 to 2, and so on. They get the floorplan without the version.
const UPGRADES: [Upgrade; VERSION - 1] =
    [add_materials_and_ladders, add_roof, add_outer_ways, add_fittings];

fn add_materials_and_ladders(plan: &mut Value) -> Result<(), String> {
    for deck in list(plan, "decks")? {
        for room in list(deck, "rooms")? {
            room["floor"] = Value::Null;
        }
        deck["materials"] = Value::Array(Vec::new());
    }
    for stairs in list(plan, "stairs")? {
        stairs["kind"] = "Stairs".into();
    }
    Ok(())
}

/// The usual one at that time.
fn add_roof(plan: &mut Value) -> Result<(), String> {
    plan["roof"] = json!({
        "edge": { "Round": { "height": 0.8, "width": 1.8 } },
        "material": null,
        "parts": [],
        "items": [],
    });
    Ok(())
}

fn add_outer_ways(plan: &mut Value) -> Result<(), String> {
    plan["outer_ways"] = Value::Array(Vec::new());
    Ok(())
}

fn add_fittings(plan: &mut Value) -> Result<(), String> {
    for deck in list(plan, "decks")? {
        for room in list(deck, "rooms")? {
            room["handmade"] = false.into();
        }
        deck["fittings"] = Value::Array(Vec::new());
    }
    Ok(())
}

fn list<'a>(value: &'a mut Value, name: &str) -> Result<&'a mut Vec<Value>, String> {
    let list = value.get_mut(name).and_then(Value::as_array_mut);
    list.ok_or(format!("it has no list of {name}"))
}

#[derive(Serialize)]
struct File<'a> {
    version: usize,
    floorplan: &'a Floorplan,
}

impl Floorplan {
    /// The version that `to_file` writes.
    pub const FILE_VERSION: usize = VERSION;

    pub fn to_file(&self) -> String {
        let file = File { version: VERSION, floorplan: self };
        serde_json::to_string_pretty(&file).expect("floorplans are serialisable") + "\n"
    }

    /// Reads what any version of `to_file` wrote. It can still have a `problem`.
    pub fn from_file(text: &str) -> Result<Self, String> {
        let mut file: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
        let version = file.get("version").and_then(Value::as_u64).unwrap_or(0) as usize;
        if version == 0 {
            return Err("this isn't a floorplan, as it doesn't say which version it has".into());
        }
        if version > VERSION {
            return Err(format!(
                "this floorplan has version {version}, but only versions up to {VERSION} are known. \
                 A newer version of the program can read it"
            ));
        }
        let mut plan = file.get_mut("floorplan").map(Value::take).ok_or("there is no floorplan")?;
        for (upgrade, from) in UPGRADES.iter().zip(1..).skip(version - 1) {
            upgrade(&mut plan)
                .map_err(|e| format!("could not upgrade from version {from}: {e}"))?;
        }
        serde_json::from_value(plan).map_err(|e| e.to_string())
    }
}
