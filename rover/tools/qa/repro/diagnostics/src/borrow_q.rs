use std::borrow::Borrow;

#[derive(PartialEq, Eq)]
pub struct Id(String);

impl Borrow<str> for Id {
    fn borrow(&self) -> &str {
        &self.0
    }
}

pub struct FlatMap<K, V> {
    keys: Vec<K>,
    values: Vec<V>,
}

impl<K: PartialEq + Eq, V> FlatMap<K, V> {
    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Eq + ?Sized,
    {
        let index = self.keys.iter().position(|k| k.borrow() == key)?;
        self.values.get(index)
    }
}

pub fn by_id(map: &FlatMap<Id, u8>, id: &Id) -> Option<u8> {
    map.get(id).copied()
}

pub fn by_str(map: &FlatMap<Id, u8>, id: &str) -> Option<u8> {
    map.get(id).copied()
}
