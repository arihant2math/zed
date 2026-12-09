#[diagnostic::on_unimplemented(message = "`{Self}` cannot be visited")]
pub trait Visit {
    fn visit(&self) -> u8;
}

#[cfg_attr(not(no_such_cfg), diagnostic::on_unimplemented(message = "no"))]
pub trait Expected {
    fn expected(&self) -> u8;
}

pub fn f<V: Visit + Expected>(v: V) -> u8 {
    v.visit() + v.expected()
}
