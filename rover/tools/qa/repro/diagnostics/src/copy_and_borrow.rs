use std::borrow::Borrow;
use std::collections::HashMap;
use std::path::Path;

#[derive(PartialEq, Eq, Hash)]
pub struct Id(String);

impl Borrow<str> for Id {
    fn borrow(&self) -> &str {
        &self.0
    }
}

pub fn lookup(map: &HashMap<Id, u8>, key: &str) -> Option<u8> {
    map.get(key).copied()
}

pub struct Named<'a> {
    dir: Option<&'a str>,
}

impl<'a> Named<'a> {
    pub fn dir(&self) -> Option<&str> {
        self.dir
    }
}

fn take(dir: Option<&Path>) -> usize {
    dir.map_or(0, |d| d.as_os_str().len())
}

pub fn twice(dir: Option<&Path>) -> usize {
    take(dir) + take(dir)
}

pub fn debug(dir: Option<&Path>) -> String {
    format!("{:?}", dir)
}

#[derive(Clone)]
pub enum Content<'a> {
    Bytes(&'a [u8]),
    ByteBuf(Vec<u8>),
}

impl<'a> Content<'a> {
    pub fn dup(&self) -> Content<'a> {
        match self {
            Content::Bytes(b) => Content::Bytes(b),
            Content::ByteBuf(b) => Content::ByteBuf(b.clone()),
        }
    }
}

pub struct Msg<'a> {
    path: &'a Path,
}

pub struct Printer<'a> {
    path: &'a Path,
}

impl<'a> Printer<'a> {
    pub fn msg(&mut self) -> Msg<'a> {
        Msg { path: self.path }
    }
}

pub fn dup_vec(x: &Vec<u8>) -> Vec<u8> {
    x.clone()
}
