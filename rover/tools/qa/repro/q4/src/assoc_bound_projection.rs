// `<S::Future as Future>::Output` is only known through the bound on the associated type
// in the trait declaration (`type Future: Future<Output = Result<..>>`).
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

pub trait Service {
    type Response;
    type Error;
    type Future: Future<Output = Result<Self::Response, Self::Error>>;
}

pub fn poll_mapped<S: Service>(fut: Pin<&mut S::Future>, cx: &mut Context<'_>) -> Poll<Result<String, S::Error>>
where
    S::Response: ToString,
{
    fut.poll(cx).map(|result| result.map(|r| r.to_string()))
}

pub async fn awaited<S: Service>(fut: S::Future) -> Option<S::Response> {
    fut.await.ok()
}

// `<I::IntoIter as Iterator>::Item` is `char` through `type IntoIter: Iterator<Item = Self::Item>`.
#[derive(Clone, Copy)]
pub struct Range {
    pub start: char,
    pub end: char,
}

pub fn singles<I: IntoIterator<Item = char>>(it: I) -> Vec<Range> {
    it.into_iter().map(|ch| Range { start: ch, end: ch }).collect() // Use of moved value
}

// `J: DoubleEndedIterator<Item = I::Item>` implies `J: Iterator<Item = I::Item>` (supertrait).
pub struct Both<I, J>(I, J);

impl<I: Iterator, J: Iterator<Item = I::Item>> Iterator for Both<I, J> {
    type Item = I::Item;
    fn next(&mut self) -> Option<I::Item> {
        self.0.next().or_else(|| self.1.next())
    }
}

impl<I, J> DoubleEndedIterator for Both<I, J> // E0277 the trait bound `Both<I, J>: Iterator` is not satisfied
where
    I: DoubleEndedIterator + ExactSizeIterator,
    J: DoubleEndedIterator<Item = I::Item> + ExactSizeIterator<Item = I::Item>,
{
    fn next_back(&mut self) -> Option<I::Item> {
        self.1.next_back().or_else(|| self.0.next_back())
    }
}
