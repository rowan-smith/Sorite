//! Workspace folders in the workbench: the Explorer's title, a folder
//! row's menu and badge. The core decides ownership and permissions; this
//! only names them. A port of the WebView workbench's `roots.ts` (its
//! wire-path helpers have no counterpart: the native workbench addresses
//! folders by the core's root ids).

/// What the workbench shows of one workspace folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootRow<Id> {
    pub id: Id,
    pub label: String,
    pub trusted: bool,
    pub sharing: bool,
}

/// What a folder row's menu item does (the host calls the core).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootAction<Id> {
    SetTrust(Id, bool),
    SetSharing(Id, bool),
    Move(Id, usize),
    Remove(Id),
}

/// The Explorer's heading: the saved workspace's name, or the folder's.
pub fn workspace_title<Id>(roots: &[RootRow<Id>], definition: Option<&str>) -> String {
    if let Some(def) = definition {
        return def
            .strip_suffix(".sorite-workspace")
            .unwrap_or(def)
            .to_string();
    }
    match roots {
        [] => String::new(),
        [one] => one.label.clone(),
        [first, rest @ ..] => format!("{} + {}", first.label, rest.len()),
    }
}

/// Menu items of a folder row: its own trust and sharing, order and
/// removal, as (label, enabled, action).
pub fn root_menu<Id: Copy + PartialEq>(
    roots: &[RootRow<Id>],
    root: &RootRow<Id>,
) -> Vec<(String, bool, RootAction<Id>)> {
    let index = roots.iter().position(|r| r.id == root.id).unwrap_or(0);
    vec![
        if root.trusted {
            (
                format!("Restrict {}", root.label),
                true,
                RootAction::SetTrust(root.id, false),
            )
        } else {
            (
                format!("Trust {}…", root.label),
                true,
                RootAction::SetTrust(root.id, true),
            )
        },
        if root.sharing {
            (
                "Turn Off Sharing".into(),
                true,
                RootAction::SetSharing(root.id, false),
            )
        } else {
            (
                "Allow Sharing…".into(),
                true,
                RootAction::SetSharing(root.id, true),
            )
        },
        (
            "Move Up".into(),
            index > 0,
            RootAction::Move(root.id, index.saturating_sub(1)),
        ),
        (
            "Move Down".into(),
            index + 1 < roots.len(),
            RootAction::Move(root.id, index + 1),
        ),
        (
            "Remove Folder from Workspace".into(),
            true,
            RootAction::Remove(root.id),
        ),
    ]
}

/// A short state shown next to a folder row's name ("" when trusted and
/// sharing).
pub fn root_badge<Id>(root: &RootRow<Id>) -> String {
    let parts: Vec<&str> = [
        (!root.trusted).then_some("restricted"),
        (!root.sharing).then_some("sharing off"),
    ]
    .into_iter()
    .flatten()
    .collect();
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u32, label: &str, trusted: bool, sharing: bool) -> RootRow<u32> {
        RootRow {
            id,
            label: label.into(),
            trusted,
            sharing,
        }
    }

    #[test]
    fn titles_the_explorer_by_the_saved_workspace_else_the_first_folder() {
        let app = row(1, "app", true, true);
        let lib = row(2, "lib", false, false);
        assert_eq!(workspace_title(std::slice::from_ref(&app), None), "app");
        assert_eq!(
            workspace_title(&[app.clone(), lib.clone()], None),
            "app + 1"
        );
        assert_eq!(
            workspace_title(&[app, lib], Some("both.sorite-workspace")),
            "both"
        );
    }

    #[test]
    fn offers_each_folder_its_own_permissions_order_and_removal() {
        let app = row(1, "app", true, true);
        let lib = row(2, "lib", false, false);
        let two = [app.clone(), lib.clone()];
        let menu = root_menu(&two, &lib);
        let shape: Vec<(&str, bool)> = menu.iter().map(|(l, e, _)| (l.as_str(), !e)).collect();
        assert_eq!(
            shape,
            [
                ("Trust lib…", false),
                ("Allow Sharing…", false),
                ("Move Up", false),
                ("Move Down", true),
                ("Remove Folder from Workspace", false),
            ]
        );
        assert_eq!(menu[0].2, RootAction::SetTrust(2, true));
        assert_eq!(menu[2].2, RootAction::Move(2, 0));
        assert_eq!(menu[4].2, RootAction::Remove(2));
        let first = root_menu(&two, &app);
        assert_eq!(first[0].0, "Restrict app");
        assert!(!first[2].1, "the first folder cannot move up");
    }

    #[test]
    fn badges_folders_that_are_restricted_or_do_not_share() {
        assert_eq!(root_badge(&row(1, "app", true, true)), "");
        assert_eq!(
            root_badge(&row(2, "lib", false, false)),
            "restricted, sharing off"
        );
        assert_eq!(root_badge(&row(3, "x", true, false)), "sharing off");
    }
}
