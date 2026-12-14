// `v @ Pattern { val, .. }` matched through a reference: both bindings are references, nothing moves.
pub enum Data {
    Value(Value, u32),
    Empty,
}

pub enum Value {
    Range { val: Box<u32>, span: u32 },
    Int(u32),
}

pub fn bounded(input: &Data) -> u32 {
    if let Data::Value(v @ Value::Range { val, .. }, ..) = input // Use of moved value
        && **val > 0
    {
        return match v {
            Value::Range { span, .. } => *span,
            Value::Int(i) => *i,
        };
    }
    0
}
