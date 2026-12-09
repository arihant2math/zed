use fixture::{add, Circle, Shape};

fn main() {
    let circle = Circle::new(2.0);
    let sum = add(1, 2);
    println!("{} {}", circle.area(), sum);
}
