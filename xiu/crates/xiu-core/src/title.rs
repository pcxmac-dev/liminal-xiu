//! The window's title: "Liminal 修" (D8, D10), and once a renderer runs, which one and on what
//! adapter ("Liminal 修 · Vulkan · NVIDIA GeForce RTX 5090"); in the shell the `backend` command names
//! the renderer (shell.rs; its banner is the same everywhere since 0.22.7). And the words shown
//! when no renderer can draw.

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

/// A native tab's program title, falling back to the profile before the program supplies one.
pub fn tab_window_title(title: Option<&str>, profile: &str) -> String {
    let name = title.filter(|s| !s.is_empty()).unwrap_or(profile);
    format!("{APP_TITLE}{SEPARATOR}{name}")
}

/// The words shown when no renderer could draw (natively Vulkan and OpenGL, in a browser WebGPU
/// and WebGL): what was tried and why each failed.
pub fn no_renderer_message(failures: &[(RenderBackend, String)]) -> String {
    let which = match failures {
        [(only, _)] => format!("{only} (the only renderer asked for) could not"),
        [(a, _), (b, _)] => format!("neither {a} nor {b} could"),
        _ => "no renderer could".to_string(),
    };
    let place = if failures
        .iter()
        .any(|(b, _)| matches!(b, RenderBackend::WebGpu | RenderBackend::WebGl))
    {
        "in this browser"
    } else {
        "on this computer"
    };
    let mut text = format!("{APP_TITLE} cannot start: {which} draw its window {place}.");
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
    fn a_tab_uses_the_program_title_or_the_profile() {
        for title in [None, Some("")] {
            assert_eq!(tab_window_title(title, "zsh"), "Liminal 修 · zsh");
        }
        assert_eq!(
            tab_window_title(Some("editor"), "zsh"),
            "Liminal 修 · editor"
        );
    }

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

    #[test]
    fn in_a_browser_the_message_names_webgpu_and_webgl() {
        let text = no_renderer_message(&[
            (RenderBackend::WebGpu, "no adapter".into()),
            (RenderBackend::WebGl, "no surface".into()),
        ]);
        assert!(
            text.contains("neither WebGPU nor WebGL could draw its window in this browser"),
            "{text}"
        );
        assert!(text.contains("WebGPU: no adapter"));
    }
}
