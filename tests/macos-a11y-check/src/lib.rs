#[path = "../../../shell/src/a11y_bridge.rs"]
pub mod a11y_bridge;

/// The adapter type the GUI holds; naming it forces accesskit_macos to compile for this target.
pub type Adapter = accesskit_winit::Adapter;
