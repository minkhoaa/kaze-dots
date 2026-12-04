#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub index: u32,
    pub active: bool,
    pub occupied: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceWindowAssignment {
    pub workspace_key: String,
    pub minimized: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputContent {
    pub workspaces: Vec<Workspace>,
    pub assignments: Vec<WorkspaceWindowAssignment>,
    pub overlay_presented: bool,
}

fn workspace_key_matches(assignment_key: &str, workspace: &Workspace) -> bool {
    if assignment_key.is_empty() {
        return false;
    }
    if (!workspace.id.is_empty() && assignment_key == workspace.id)
        || (!workspace.name.is_empty() && assignment_key == workspace.name)
        || (workspace.index > 0 && assignment_key == workspace.index.to_string())
    {
        return true;
    }
    if workspace.id.is_empty() || workspace.id != workspace.name {
        return false;
    }
    let digits = workspace
        .name
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    if digits == 0 {
        return false;
    }
    let bytes = workspace.name.as_bytes();
    if digits < bytes.len() && bytes[digits] != b':' && bytes[digits] != b' ' {
        return false;
    }
    assignment_key == &workspace.name[..digits]
}

pub fn output_has_content(content: &OutputContent, fallback: Option<bool>) -> bool {
    let Some(active) = content.workspaces.iter().find(|workspace| workspace.active) else {
        return false;
    };
    if content.overlay_presented {
        return true;
    }
    for assignment in &content.assignments {
        if assignment.minimized == Some(true) {
            continue;
        }
        if workspace_key_matches(&assignment.workspace_key, active) {
            return true;
        }
    }
    if !content.assignments.is_empty() {
        return false;
    }
    if fallback == Some(false) {
        return false;
    }
    active.occupied
}

pub fn wants_pinned_visible(
    content: &OutputContent,
    overview_open: bool,
    fallback: Option<bool>,
) -> bool {
    overview_open || !output_has_content(content, fallback)
}
