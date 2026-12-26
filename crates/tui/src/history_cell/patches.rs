//! Patch summary transcript helpers.

use super::*;
use crate::terminal_hyperlinks::remap_wrapped_line;
use crate::wrapping::word_wrap_line;
use std::sync::Mutex;

#[derive(Debug)]
pub(crate) struct PatchHistoryCell {
    path: PathBuf,
    change: FileChange,
    cwd: PathBuf,
    display_cache: Mutex<Option<(PatchDisplayCacheKey, FileChangeDisplayLines)>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PatchDisplayCacheKey {
    width: u16,
    syntax_theme_revision: u64,
    terminal_fg: Option<(u8, u8, u8)>,
    terminal_bg: Option<(u8, u8, u8)>,
    color_level: crate::terminal_palette::StdoutColorLevel,
}

impl PatchHistoryCell {
    fn cached_display_lines(&self, width: u16) -> FileChangeDisplayLines {
        let width = width.max(1);
        let key = PatchDisplayCacheKey {
            width,
            syntax_theme_revision: crate::render::highlight::syntax_theme_revision(),
            terminal_fg: crate::terminal_palette::default_fg(),
            terminal_bg: crate::terminal_palette::default_bg(),
            color_level: crate::terminal_palette::stdout_color_level(),
        };
        let mut cache = self
            .display_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((cached_key, lines)) = cache.as_ref()
            && *cached_key == key
        {
            return lines.clone();
        }

        let source = plain_hyperlink_lines(create_file_diff_summary(
            &self.path,
            &self.change,
            &self.cwd,
            usize::from(width),
        ));
        let mut wrapped = Vec::new();
        let mut heading_rows = 0;
        for (index, line) in source.iter().enumerate() {
            let rows = remap_wrapped_line(
                line,
                word_wrap_line(&line.line, usize::from(width))
                    .into_iter()
                    .map(|line| crate::render::line_utils::line_to_static(&line))
                    .collect(),
            );
            if index == 0 {
                heading_rows = rows.len();
            }
            wrapped.extend(rows);
        }
        let lines = FileChangeDisplayLines {
            lines: wrapped.into(),
            heading_rows,
        };
        *cache = Some((key, lines.clone()));
        lines
    }
}

impl HistoryCell for PatchHistoryCell {
    fn display_lines(&self, width: u16) -> Vec<Line<'static>> {
        self.cached_display_lines(width)
            .lines
            .iter()
            .map(|line| line.line.clone())
            .collect()
    }

    fn raw_lines(&self) -> Vec<Line<'static>> {
        plain_lines(create_file_diff_summary(
            &self.path,
            &self.change,
            &self.cwd,
            RAW_DIFF_SUMMARY_WIDTH,
        ))
    }

    fn display_hyperlink_lines(&self, width: u16) -> Vec<HyperlinkLine> {
        self.cached_display_lines(width).lines.to_vec()
    }

    fn file_change_display_lines(&self, width: u16) -> Option<FileChangeDisplayLines> {
        Some(self.cached_display_lines(width))
    }

    fn is_file_change(&self) -> bool {
        true
    }
}
/// Create one independently collapsible history cell per changed file.
pub(crate) fn new_patch_events(
    changes: HashMap<PathBuf, FileChange>,
    cwd: &Path,
) -> Vec<PatchHistoryCell> {
    let mut changes = changes.into_iter().collect::<Vec<_>>();
    changes.sort_by(|left, right| left.0.cmp(&right.0));
    changes
        .into_iter()
        .map(|(path, change)| new_patch_event(path, change, cwd))
        .collect()
}

pub(crate) fn new_patch_event(path: PathBuf, change: FileChange, cwd: &Path) -> PatchHistoryCell {
    PatchHistoryCell {
        path,
        change,
        cwd: cwd.to_path_buf(),
        display_cache: Mutex::new(None),
    }
}

pub(crate) fn new_patch_apply_failure(stderr: String) -> PlainHistoryCell {
    let mut lines: Vec<Line<'static>> = Vec::new();

    // Failure title
    lines.push(Line::from("✘ Failed to apply patch".magenta().bold()));

    if !stderr.trim().is_empty() {
        let output = output_lines(
            Some(&CommandOutput::new(/*exit_code*/ 1, stderr)),
            OutputLinesParams {
                line_limit: TOOL_CALL_MAX_LINES,
                only_err: true,
                include_angle_pipe: true,
                include_prefix: true,
            },
        );
        lines.extend(output.lines);
    }

    PlainHistoryCell { lines }
}
