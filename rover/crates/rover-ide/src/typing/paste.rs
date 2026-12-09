use std::any::Any;
use std::sync::Arc;

use rover_base::text::TextSize;
use rover_db::RoverDb;

use crate::framework::{Editor, RangeMarkerId};

pub mod json_struct_parser;
pub use self::json_struct_parser::*;
pub mod rs_convert_json_to_struct_copy_paste_processor;
pub use self::rs_convert_json_to_struct_copy_paste_processor::*;
pub mod rs_import_copy_paste_processor;
pub use self::rs_import_copy_paste_processor::*;

/// Clipboard contents: the copied text and the data copy-paste processors collected on copy,
/// looked up by type.
#[derive(Clone, Default)]
pub struct Transferable {
    text: Option<String>,
    data: Vec<Arc<dyn Any + Send + Sync>>,
}

impl Transferable {
    pub fn new(text: Option<String>) -> Transferable {
        Transferable {
            text,
            data: Vec::new(),
        }
    }

    pub fn add_data<T: Any + Send + Sync>(&mut self, data: T) {
        self.data.push(Arc::new(data));
    }

    pub fn with_data<T: Any + Send + Sync>(mut self, data: T) -> Transferable {
        self.add_data(data);
        self
    }

    /// The plain text of the clipboard.
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    pub fn transfer_data<T: Any>(&self) -> Option<&T> {
        self.data.iter().find_map(|data| data.downcast_ref::<T>())
    }
}

/// Collects data on copy and post-processes the pasted text with it on paste.
pub trait CopyPastePostProcessor {
    type Data: Any + Send + Sync;

    /// Collects the data to store in the clipboard when the ranges of the file of `editor` are
    /// copied.
    fn collect_transferable_data(
        &self,
        db: &RoverDb,
        editor: &Editor,
        start_offsets: &[TextSize],
        end_offsets: &[TextSize],
    ) -> Vec<Self::Data>;

    fn extract_transferable_data(&self, content: &Transferable) -> Vec<Self::Data>;

    /// Post-processes text just pasted into `editor` at `bounds`.
    fn process_transferable_data(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        bounds: RangeMarkerId,
        caret_offset: TextSize,
        indented: &mut bool,
        values: &[Self::Data],
    );
}
