use crate::{
    ledger::{self, Ledger},
    look::Held,
    player,
    stick::Stick,
    update::{self, Order},
    Result,
};
use ::stick::{hand::{self, Who}, look::name, model::Slot};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

const SCHEMA: u32 = 1;
const FILE: &str = "look.json";
const PROFILE: &str = "djprofile.nxs";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Look {
    schema: u32,
    categories: Vec<String>,
    sorts: Vec<String>,
    column: String,
    background: u8,
    colors: Vec<String>,
    display: Option<String>,
    profile: Option<String>,
}

fn visible(slots: &[Slot]) -> Vec<String> {
    let mut shown = slots.iter().filter(|slot| slot.shown).collect::<Vec<_>>();
    shown.sort_by_key(|slot| slot.order);
    shown.into_iter().map(|slot| name(slot.item).unwrap_or_default().to_owned()).collect()
}

fn alike(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.trim().eq_ignore_ascii_case(b.trim()))
}

impl Look {
    fn seen(stick: &Stick, held: &Held) -> Option<Self> {
        let now = &held.one.as_ref()?.library.look;
        let column = now.column.filter(|item| now.sorts.iter().any(|slot| slot.item == *item));
        let file = |name: &str| stick.read(&format!("PIONEER/{name}"), 1024).ok().flatten().map(|data| player::text(&data));
        let display = file(player::DISPLAY).filter(|text| player::files(None, &BTreeMap::from([(player::DISPLAY.to_owned(), text.clone())])).is_ok());
        Some(Self {
            schema: SCHEMA,
            categories: visible(&now.menus),
            sorts: visible(&now.sorts),
            column: column.and_then(name).unwrap_or_default().to_owned(),
            background: now.background,
            colors: now.colors.to_vec(),
            display,
            profile: file(PROFILE),
        })
    }

    fn wanted(order: &Order) -> Result<Self> {
        let files = update::look_of(order)?.0.into_iter().map(|(name, data)| (name, player::text(&data))).collect::<BTreeMap<_, _>>();
        Ok(Self {
            schema: SCHEMA,
            categories: order.categories.clone().unwrap_or_default(),
            sorts: order.sorts.clone().unwrap_or_default(),
            column: order.sub_column.clone().unwrap_or_default(),
            background: order.background.unwrap_or(0),
            colors: order.color_names.clone(),
            display: files.get(player::DISPLAY).cloned(),
            profile: files.get(PROFILE).cloned(),
        })
    }

    fn has(&self, wanted: &Self) -> bool {
        (wanted.categories.is_empty() || alike(&self.categories, &wanted.categories))
            && (wanted.sorts.is_empty() || alike(&self.sorts, &wanted.sorts))
            && (wanted.column.is_empty() || self.column.eq_ignore_ascii_case(&wanted.column))
            && self.background == wanted.background
            && (wanted.colors.is_empty() || self.colors == wanted.colors)
            && (wanted.display.is_none() || self.display == wanted.display)
            && (wanted.profile.is_none() || self.profile == wanted.profile)
    }

    fn read(folder: &Path) -> Option<Self> {
        serde_json::from_slice::<Self>(&hand::read(&folder.join(FILE)).ok()??).ok().filter(|look| look.schema == SCHEMA)
    }

    fn dress(self, order: &mut Order, folder: &Path) -> Result<()> {
        order.categories = Some(self.categories);
        order.sorts = Some(self.sorts);
        order.sub_column = Some(self.column);
        order.background = Some(self.background);
        order.color_names = self.colors;
        order.display = None;
        order.player_files.remove(player::DISPLAY);
        if let Some(text) = self.display {
            order.player_files.insert(player::DISPLAY.to_owned(), text);
        }
        if let Some(data) = self.profile.as_deref().and_then(player::bytes) {
            let path = folder.join(format!("look-{}", hand::chance())).join(PROFILE);
            hand::folders(path.parent().unwrap_or(folder))?;
            hand::write(&path, &data)?;
            order.profile = Some(path);
        }
        Ok(())
    }
}

pub fn keep(folder: &Path, stick: &Stick, held: &Held) {
    let Some(look) = Look::seen(stick, held).filter(|look| Look::read(folder).as_ref() != Some(look)) else { return };
    if let Ok(data) = serde_json::to_vec_pretty(&look) {
        let _ = ledger::store(Who::Record, &folder.join(FILE), &data, &|data| serde_json::from_slice::<Look>(data).is_ok_and(|look| look.schema != 0));
    }
}

pub fn named(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

pub fn follow(order: &mut Order, stick: &Stick, held: &Held, folder: &Path) -> Result<bool> {
    let Some(partner) = order.like.clone().filter(|key| *key != stick.key) else { return Ok(false) };
    if !named(&partner) {
        return Err("Unknown USB".into());
    }
    let home = order.record.join(partner);
    let settings = Ledger::read(&home)?.settings;
    let ours = order.restyle || !settings.is_empty() && settings != update::look_of(order)?.1;
    if let Some(look) = Look::read(&home).filter(|_| !ours) {
        if !look.has(&Look::wanted(order)?) {
            look.dress(order, folder)?;
        }
    }
    let wanted = Look::wanted(order)?;
    Ok(!held.blank() && Look::seen(stick, held).is_none_or(|now| !now.has(&wanted)))
}
