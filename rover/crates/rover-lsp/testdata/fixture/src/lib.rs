//! A small crate the language server tests run against.

pub mod playground;
pub mod shapes;

pub use shapes::{Circle, Shape, Square};

/// Adds two numbers.
///
/// Returns their sum.
pub fn add(left: i32, right: i32) -> i32 {
    left + right
}

pub fn total_area(shapes: &[&dyn Shape]) -> f64 {
    shapes.iter().map(|shape| shape.area()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_numbers() {
        assert_eq!(add(1, 2), 3);
    }
}
