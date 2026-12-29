#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::document::decode;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::model::Trust;
use loom_runtime::session::Session;

pub struct Cells;

impl TextHost for Cells {
    fn text(&mut self, item: TextItem<'_>, max_width: f64) -> TextAnswer {
        let columns = ((max_width.clamp(0.0, 8e6) / 8.0) as usize).clamp(1, 1_000_000);
        let (mut rows, mut longest) = (0, 0);
        for line in item.text.split('\n') {
            let count = line.encode_utf16().count();
            rows += count.div_ceil(columns).max(1);
            longest = longest.max(count);
        }
        if item.line_limit > 0 {
            rows = rows.min(item.line_limit as usize);
        }
        TextAnswer {
            size: Size {
                width: columns.min(longest) as f64 * 8.0,
                height: rows as f64 * 16.0,
            },
            reusable: true,
        }
    }

    fn segment_width(&mut self, label: &str, _: f32) -> Option<f64> {
        Some(label.encode_utf16().count() as f64 * 8.0)
    }

    fn weighted_width(&mut self, label: &str, size: f32, _: &str) -> Option<f64> {
        self.segment_width(label, size)
    }

    fn marker_width(&mut self, _: f32) -> Option<f64> {
        Some(8.0)
    }

    fn line_size(&mut self, text: &str, size: f32, _: f32, room: Option<f64>) -> Option<Size> {
        let width = self.segment_width(text, size)?.min(room.unwrap_or(f64::INFINITY));
        Some(Size { width, height: 16.0 })
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 16.0, height: 16.0 }
    }
}

fn main() {
    let viewport = Size { width: 400.0, height: 700.0 };
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path).unwrap();
        let opened = decode(&bytes, DecodeProfile::Bundled)
            .map_err(|e| e.to_string())
            .and_then(|d| Session::open(d, Trust::App).map_err(|e| format!("{e:?}")));
        let session = match opened {
            Ok(session) => session,
            Err(error) => {
                println!("{path}: {error}");
                continue;
            }
        };
        let mut page = PageLayout::default();
        page.layout.scale = 1.0;
        if let Err(error) = page.layout(&session, &mut Cells, viewport) {
            println!("{path}: layout {error:?}");
            continue;
        }
        println!("{path}: {} elements", session.instances().len());
        for index in 0..session.instances().len() {
            let node = page.layout.n(page.element(index).unwrap());
            let f = node.frame;
            println!("  {index} {:?} {} {} {} {}", node.kind, f.x, f.y, f.width, f.height);
        }
    }
}
