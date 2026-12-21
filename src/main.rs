mod app;
mod assets;
mod attachments;
mod formatting;
mod metrics;
mod ollama;
mod renderer;
mod search;
mod settings;
mod store;
mod ui;

use libadwaita as adw;
use libadwaita::prelude::*;

fn main() {
    let app = adw::Application::builder()
        .application_id("io.github.chi1180.Maimakterion")
        .build();

    app.connect_activate(ui::window::build_ui);

    app.run();
}
