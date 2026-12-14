extern crate proc_macro;

use proc_macro::TokenStream;

/// Re-emits the item unchanged.
#[proc_macro_attribute]
pub fn ty(_attr: TokenStream, item: TokenStream) -> TokenStream {
    item
}
