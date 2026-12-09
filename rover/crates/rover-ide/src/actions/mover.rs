pub mod rs_comma_list_element_up_down_mover;
pub use self::rs_comma_list_element_up_down_mover::*;
pub mod rs_item_up_down_mover;
pub use self::rs_item_up_down_mover::*;
pub mod rs_line_mover;
pub use self::rs_line_mover::*;
pub mod rs_match_arm_up_down_mover;
pub use self::rs_match_arm_up_down_mover::*;
pub mod rs_statement_up_down_mover;
pub use self::rs_statement_up_down_mover::*;

/// The movers registered as `statementUpDownMover` extensions, in registration order.
pub static ALL_STATEMENT_UP_DOWN_MOVERS: &[&dyn StatementUpDownMover] = &[
    &RsCommaListElementUpDownMover,
    &RsMatchArmUpDownMover,
    &RsStatementUpDownMover,
    &RsItemUpDownMover,
];
