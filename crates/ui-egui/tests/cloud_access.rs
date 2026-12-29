// SPDX-License-Identifier: MIT
#![cfg(not(target_arch = "wasm32"))]

#[test]
fn visiting_preferences_never_opens_a_browser_on_its_own() {
    let context = egui::Context::default();
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        assert!(!nodalia_cloud_ui::preferences(ui, "celdas", "es"));
    });
    output.textures_delta.clear();
    let commands = &output.platform_output.commands;
    assert!(!commands.iter().any(|cmd| matches!(cmd, egui::OutputCommand::OpenUrl(_))));
}
