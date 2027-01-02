//! Keep hand-painted controls and custom input feedback out of the calendar.
use std::path::Path;

fn check(path: &Path) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).unwrap() {
            check(&entry.unwrap().path());
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        let source = std::fs::read_to_string(path).unwrap();
        for (line, text) in source.lines().enumerate() {
            if text.trim_start().starts_with("//") {
                continue;
            }
            for token in [
                "canvas(",
                ".paint_quad(",
                ".hover(",
                ".on_mouse_down(",
                "CursorStyle::PointingHand",
                ".overflow_y_scroll(",
            ] {
                assert!(
                    !text.contains(token),
                    "{}:{} uses {token}. Use the shared widget or document a scoped exception.",
                    path.display(),
                    line + 1
                );
            }
        }
    }
}

#[test]
fn calendar_controls_use_skaera() {
    check(Path::new("src/diary"));
}
