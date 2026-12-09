//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/settings/RsCodeStyleSettings.kt

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsCodeStyleSettings {
    pub align_ret_type: bool,
    pub align_where_clause: bool,
    pub align_type_params: bool,
    pub align_where_bounds: bool,
    pub indent_where_clause: bool,
    pub allow_one_line_match: bool,
    pub min_number_of_blanks_between_items: i32,
    pub preserve_punctuation: bool,
    pub space_around_assoc_type_binding: bool,
}

impl RsCodeStyleSettings {
    pub const TAG_NAME: &'static str = "RsCodeStyleSettings";
}

impl Default for RsCodeStyleSettings {
    fn default() -> RsCodeStyleSettings {
        RsCodeStyleSettings {
            align_ret_type: true,
            align_where_clause: false,
            align_type_params: false,
            align_where_bounds: true,
            indent_where_clause: true,
            allow_one_line_match: false,
            min_number_of_blanks_between_items: 1,
            preserve_punctuation: false,
            space_around_assoc_type_binding: false,
        }
    }
}
