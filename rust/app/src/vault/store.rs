//! Stands in for the system's store where the tests run on Linux, which GucciBot isn't made for. Kept in memory only.

use std::{collections::BTreeMap, sync::Mutex};

use super::{Item, MOST};

static ITEMS: Mutex<BTreeMap<(String, String), Vec<u8>>> = Mutex::new(BTreeMap::new());

fn key(item: &Item) -> (String, String) {
    (item.service.clone(), item.account.clone())
}

pub fn read(item: &Item) -> Result<Option<Vec<u8>>, &'static str> {
    Ok(ITEMS.lock().unwrap().get(&key(item)).cloned())
}

pub fn exists(item: &Item) -> Result<bool, &'static str> {
    Ok(ITEMS.lock().unwrap().contains_key(&key(item)))
}

pub fn write(item: &Item, value: &[u8]) -> Result<(), &'static str> {
    if value.len() > MOST {
        return Err(super::FAILED);
    }
    ITEMS.lock().unwrap().insert(key(item), value.to_vec());
    Ok(())
}

pub fn delete(item: &Item) -> Result<(), &'static str> {
    ITEMS.lock().unwrap().remove(&key(item));
    Ok(())
}

pub fn accounts(service: &str) -> Result<Vec<String>, &'static str> {
    let items = ITEMS.lock().unwrap();
    Ok(items.keys().filter(|(of, _)| of == service).map(|(_, account)| account.clone()).collect())
}
