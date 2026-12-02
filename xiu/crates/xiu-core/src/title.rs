//! The window's title: "Liminal 修" (D8, D10), and once a renderer runs, which one and on what
//! adapter ("Liminal 修 · Vulkan · NVIDIA GeForce RTX 5090"). There is no text drawn in the
//! surface yet, so the title is where the renderer is named this week.

use crate::RenderBackend;

/// The app's name as its window shows it (UTF-8).
pub const APP_TITLE: &str = "Liminal 修";

/// What separates the parts of the title.
pub const SEPARATOR: &str = " · ";

/// The window title, with the renderer and adapter once they are known.
pub fn window_title(running: Option<(RenderBackend, &str)>) -> String {
    match running {
        None => APP_TITLE.to_string(),
        Some((backend, adapter)) => {
            let adapter = adapter.trim();
            if adapter.is_empty() {
                format!("{APP_TITLE}{SEPARATOR}{backend}")
            } else {
                format!("{APP_TITLE}{SEPARATOR}{backend}{SEPARATOR}{adapter}")
            }
        }
    }
}

/// The words shown when neither Vulkan nor OpenGL could draw: what was tried and why each failed.
pub fn no_renderer_message(failures: &[(RenderBackend, String)]) -> String {
    let which = match failures {
        [(only, _)] => format!("{only} (the only renderer asked for) could not"),
        _ => "neither Vulkan nor OpenGL could".to_string(),
    };
    let mut text = format!("{APP_TITLE} cannot start: {which} draw its window on this computer.");
    for (backend, why) in failures {
        text.push_str(&format!("\n\n{backend}: {why}"));
    }
    text.push_str("\n\nUpdating the graphics driver may help.");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_is_liminal_xiu_in_utf8() {
        assert_eq!(window_title(None), "Liminal 修");
        assert_eq!(
            "修".as_bytes(),
            [0xE4, 0xBF, 0xAE],
            "修 is U+4FEE, three bytes in UTF-8"
        );
        assert!(window_title(None).ends_with('\u{4FEE}'));
    }

    #[test]
    fn the_title_names_the_renderer_and_the_adapter() {
        assert_eq!(
            window_title(Some((RenderBackend::Vulkan, "NVIDIA GeForce RTX 5090"))),
            "Liminal 修 · Vulkan · NVIDIA GeForce RTX 5090"
        );
        assert_eq!(
            window_title(Some((RenderBackend::Gl, " Intel(R) UHD Graphics "))),
            "Liminal 修 · OpenGL · Intel(R) UHD Graphics"
        );
        assert_eq!(
            window_title(Some((RenderBackend::Gl, ""))),
            "Liminal 修 · OpenGL"
        );
    }

    #[test]
    fn the_message_without_a_renderer_says_what_was_tried() {
        let text = no_renderer_message(&[
            (RenderBackend::Vulkan, "no adapter".into()),
            (RenderBackend::Gl, "no surface".into()),
        ]);
        assert!(text.starts_with("Liminal 修 cannot start"));
        assert!(text.contains("Vulkan: no adapter"));
        assert!(text.contains("OpenGL: no surface"));
        assert!(text.contains("neither Vulkan nor OpenGL could draw"));
        assert!(!text.contains("DirectX") && !text.contains("DX12"));
        // with one renderer asked for (LIMINAL_XIU_BACKEND), the words name that one only
        let one = no_renderer_message(&[(RenderBackend::Vulkan, "no surface".into())]);
        assert!(
            one.contains("Vulkan (the only renderer asked for) could not draw"),
            "{one}"
        );
        assert!(!one.contains("OpenGL"), "{one}");
    }
}
