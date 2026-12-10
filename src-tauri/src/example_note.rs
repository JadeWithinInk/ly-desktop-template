use crate::projects::{ProjectContext, Projects, atomic_file};
use serde::Serialize;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use tauri::State;

const MODULE: &str = "example-note";
const MAX_CHARS: usize = 2000;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    project_id: String,
    text: String,
    saved_here_at: Option<String>,
}

fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn load(project: &ProjectContext) -> io::Result<Note> {
    Ok(Note {
        project_id: project.id().to_owned(),
        text: read_optional(&project.portable_dir(MODULE)?.join("note.txt"))?.unwrap_or_default(),
        saved_here_at: read_optional(&project.local_dir(MODULE)?.join("saved-at.txt"))?,
    })
}

fn save(project: &ProjectContext, text: &str) -> io::Result<Note> {
    if text.chars().count() > MAX_CHARS {
        return Err(io::Error::other(format!("备注最长 {MAX_CHARS} 字符")));
    }
    atomic_file(&project.portable_dir(MODULE)?.join("note.txt"), |file| {
        file.write_all(text.as_bytes())
    })?;
    atomic_file(&project.local_dir(MODULE)?.join("saved-at.txt"), |file| {
        file.write_all(chrono::Local::now().to_rfc3339().as_bytes())
    })?;
    load(project)
}

fn load_current(projects: &Projects) -> io::Result<Option<Note>> {
    let Some(current) = projects.current() else {
        return Ok(None);
    };
    load(&projects.context(&current.id)?).map(Some)
}

#[tauri::command(async)]
pub fn example_note_read(projects: State<'_, Projects>) -> Result<Option<Note>, String> {
    load_current(&projects).map_err(|err| err.to_string())
}

#[tauri::command(async)]
pub fn example_note_write(
    projects: State<'_, Projects>,
    project_id: String,
    text: String,
) -> Result<Note, String> {
    projects
        .context(&project_id)
        .and_then(|project| save(&project, &text))
        .map_err(|err| err.to_string())
}

pub struct NoteDiagnostics(pub Projects);

impl crate::diagnostics::DiagnosticsModule for NoteDiagnostics {
    const NAME: &'static str = MODULE;

    fn collect(&self, files: &mut crate::diagnostics::ModuleFiles) -> Result<(), String> {
        let note = load_current(&self.0).map_err(|err| err.to_string())?;
        files.add_json(
            "summary.json",
            &serde_json::json!({
                "currentProjectId": note.as_ref().map(|n| &n.project_id),
                "noteChars": note.as_ref().map(|n| n.text.chars().count()),
                "savedHere": note.as_ref().map(|n| n.saved_here_at.is_some()),
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn note_is_saved_in_its_own_project() {
        let data = tempdir().unwrap();
        let projects = Projects::open(data.path()).unwrap();
        let first = projects.create_for_test("A");
        let second = projects.create_for_test("B");

        let empty = load(&first).unwrap();
        assert_eq!((empty.text.as_str(), empty.saved_here_at), ("", None));

        let saved = save(&first, "首件检验备注").unwrap();
        assert_eq!(saved.project_id, first.id());
        assert_eq!(saved.text, "首件检验备注");
        assert!(saved.saved_here_at.is_some());
        assert_eq!(
            fs::read_to_string(first.portable_dir(MODULE).unwrap().join("note.txt")).unwrap(),
            "首件检验备注"
        );
        assert_eq!(load(&second).unwrap().text, "");

        assert!(save(&first, &"长".repeat(MAX_CHARS + 1)).is_err());
        assert_eq!(load(&first).unwrap().text, "首件检验备注");
    }
}
