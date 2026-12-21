//! Helpers for reading and selecting entries in the model dropdown.

use gtk4::prelude::*;

/// Names currently shown in the model dropdown, skipping placeholder rows.
pub(crate) fn model_names(dropdown: &gtk4::DropDown) -> Vec<String> {
    let Some(model) = dropdown.model() else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for index in 0..model.n_items() {
        let Some(item) = model.item(index) else {
            continue;
        };
        let Ok(string) = item.downcast::<gtk4::StringObject>() else {
            continue;
        };
        let name = string.string().to_string();
        if name.is_empty()
            || name.starts_with("No models")
            || name.starts_with("Loading")
            || name.starts_with("Error")
        {
            continue;
        }
        names.push(name);
    }
    names
}

pub(crate) fn selected_model(dropdown: &gtk4::DropDown) -> Option<String> {
    let item = dropdown.selected_item()?;
    let string = item.downcast::<gtk4::StringObject>().ok()?;
    let name = string.string().to_string();
    if name.is_empty()
        || name.starts_with("No models")
        || name.starts_with("Loading")
        || name.starts_with("Error")
    {
        return None;
    }
    Some(name)
}

pub(crate) fn select_model(dropdown: &gtk4::DropDown, name: &str) {
    let Some(model) = dropdown.model() else {
        return;
    };
    for index in 0..model.n_items() {
        let Some(item) = model.item(index) else {
            continue;
        };
        let Ok(string) = item.downcast::<gtk4::StringObject>() else {
            continue;
        };
        if string.string() == name {
            dropdown.set_selected(index);
            return;
        }
    }
}
