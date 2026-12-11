use super::example_settings::ExampleProjectSettings;
use crate::i18n::{Text, text};
use crate::projects::{ProjectContext, ProjectModule, Projects, atomic_file};
use crate::tasks::{NewTask, TaskHandle, Tasks};
use serde::Serialize;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;
use tauri::State;

const MODULE: &str = "example-note";
const MAX_CHARS: usize = 2000;
const REPORT_FILE: &str = "report.txt";
const REPORT_STEPS: u32 = 5;
const REPORT_STEP_DELAY: Duration = Duration::from_millis(1500);

pub struct NoteData;

impl ProjectModule for NoteData {
    const NAME: &'static str = MODULE;
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    project_id: String,
    text: String,
    saved_here_at: Option<String>,
    report: Option<String>,
}

fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn load(project: &ProjectContext) -> io::Result<Note> {
    let portable = project.portable_dir(MODULE)?;
    Ok(Note {
        project_id: project.id().to_owned(),
        text: read_optional(&portable.join("note.txt"))?.unwrap_or_default(),
        saved_here_at: read_optional(&project.local_dir(MODULE)?.join("saved-at.txt"))?,
        report: read_optional(&portable.join(REPORT_FILE))?,
    })
}

fn save(project: &ProjectContext, text: &str) -> io::Result<Note> {
    if text.chars().count() > MAX_CHARS {
        return Err(io::Error::other(text!(
            "example.noteTooLong",
            max = MAX_CHARS
        )));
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
pub fn example_note_read(projects: State<'_, Projects>) -> Result<Option<Note>, Text> {
    load_current(&projects).map_err(Text::from)
}

/// 读取指定项目的备注，供绑定项目的备注窗口使用。
#[tauri::command(async)]
pub fn example_note_load(
    projects: State<'_, Projects>,
    project_id: String,
) -> Result<Note, String> {
    projects
        .context(&project_id)
        .and_then(|project| load(&project))
        .map_err(|err| err.to_string())
}

#[tauri::command(async)]
pub fn example_note_write(
    projects: State<'_, Projects>,
    project_id: String,
    text: String,
) -> Result<Note, Text> {
    projects
        .context(&project_id)
        .and_then(|project| save(&project, &text))
        .map_err(Text::from)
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

fn write_report(project: &ProjectContext) -> io::Result<()> {
    let note = load(project)?;
    let title = project
        .settings::<ExampleProjectSettings>()
        .map_err(io::Error::other)?
        .report_title;
    let report = text!(
        "example.report.content",
        title = title,
        project = project.name(),
        time = chrono::Local::now().to_rfc3339(),
        chars = note.text.chars().count(),
    )
    .localized();
    atomic_file(&project.portable_dir(MODULE)?.join(REPORT_FILE), |file| {
        file.write_all(report.as_bytes())
    })
}

async fn generate_report(task: TaskHandle, step_delay: Duration) -> Result<Text, Text> {
    for step in 1..=REPORT_STEPS {
        task.progress(
            Some(f64::from(step - 1) / f64::from(REPORT_STEPS)),
            text!("example.report.step", step = step, total = REPORT_STEPS),
        );
        task.sleep(step_delay).await?;
    }
    task.check()?;
    task.progress(Some(1.0), text!("example.report.writing"));
    let project = task.project()?;
    write_report(&project).map_err(|e| text!("example.report.writeFailed", error = e))?;
    Ok(text!("example.report.done", project = project.name()))
}

fn start_report(tasks: &Tasks, project_id: String, step_delay: Duration) -> Result<u64, Text> {
    tasks.start(
        NewTask {
            module: MODULE,
            title: text!("example.report.title"),
            project_id: Some(project_id),
        },
        move |task| generate_report(task, step_delay),
    )
}

#[tauri::command]
pub fn example_report_start(tasks: State<'_, Tasks>, project_id: String) -> Result<u64, Text> {
    start_report(&tasks, project_id, REPORT_STEP_DELAY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::TaskStatus;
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

    #[tokio::test]
    async fn report_is_written_to_the_project_it_started_in() {
        let data = tempdir().unwrap();
        let projects = Projects::open(data.path()).unwrap();
        let tasks = Tasks::new(projects.clone());
        let first = projects.create_for_test("A");
        let second = projects.create_for_test("B");
        save(&first, "首件").unwrap();
        first
            .update_settings::<ExampleProjectSettings>(|s| s.report_title = "首件报告".into())
            .unwrap();

        let id = start_report(&tasks, first.id().into(), Duration::from_millis(20)).unwrap();
        projects.switch(second.id()).unwrap();
        let done = tasks.wait(id).await;
        assert_eq!(done.status, TaskStatus::Succeeded, "{:?}", done.message);
        let report = load(&first).unwrap().report.unwrap();
        assert!(report.starts_with("首件报告\n"));
        assert!(report.contains("项目：A") && report.contains("备注字数：2"));
        assert!(load(&second).unwrap().report.is_none());

        let id = start_report(&tasks, second.id().into(), Duration::from_secs(60)).unwrap();
        tasks.cancel(id).unwrap();
        assert_eq!(tasks.wait(id).await.status, TaskStatus::Cancelled);
        assert!(load(&second).unwrap().report.is_none());
    }
}
