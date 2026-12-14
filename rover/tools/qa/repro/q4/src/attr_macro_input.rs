// The input of an attribute macro is not Rust that rustc checks: the macro (like diesel's
// `#[declare_sql_function]`) replaces it. Its expansion is what must be analyzed.
#[rover_qa_q4_attr::sql_functions]
extern "SQL" {
    // Extern blocks must be unsafe; E0703 Invalid ABI: found SQL
    fn max<ST>(expr: ST) -> ST; // E0044 Foreign items may not have type parameters
}

pub fn uses_generated() -> &'static str {
    max::NAME
}
