//! Web-search activity history cells.

use super::*;

#[derive(Debug)]
struct WebSearchCallEntry {
    call_id: String,
    query: String,
    action: Option<WebSearchAction>,
    start_time: Instant,
    completed: bool,
    completed_at: Option<Instant>,
}

fn web_search_action_label_and_detail(
    action: Option<&WebSearchAction>,
    query: &str,
) -> (&'static str, &'static str, String) {
    match action {
        Some(WebSearchAction::OpenPage { url }) => {
            let url = url.clone().unwrap_or_else(|| query.to_string());
            ("Opened page", " ", url)
        }
        Some(WebSearchAction::FindInPage { url, pattern }) => {
            let detail = match (pattern, url) {
                (Some(pattern), Some(url)) => format!("'{pattern}' in {url}"),
                (Some(pattern), None) => format!("'{pattern}'"),
                (None, Some(url)) => url.clone(),
                (None, None) => query.to_string(),
            };
            ("Searched page", " for ", detail)
        }
        Some(WebSearchAction::Search {
            query: action_query,
            queries,
        }) => {
            let detail = action_query
                .clone()
                .filter(|q| !q.is_empty())
                .unwrap_or_else(|| {
                    let items = queries.as_ref();
                    let first = items
                        .and_then(|queries| queries.first())
                        .cloned()
                        .unwrap_or_default();
                    if items.is_some_and(|queries| queries.len() > 1) && !first.is_empty() {
                        format!("{first} ...")
                    } else if !first.is_empty() {
                        first
                    } else {
                        query.to_string()
                    }
                });
            ("Searched the web", " for ", detail)
        }
        Some(WebSearchAction::Other) | None => ("Searched the web", " for ", query.to_string()),
    }
}

impl WebSearchCallEntry {
    fn preview_line(&self) -> Line<'static> {
        let (header, separator, detail) =
            web_search_action_label_and_detail(self.action.as_ref(), &self.query);
        let mut spans = match self.action.as_ref() {
            Some(WebSearchAction::OpenPage { .. }) => vec!["Opened".cyan(), " page".into()],
            Some(WebSearchAction::FindInPage { .. }) => vec!["Searched".cyan(), " page".into()],
            _ => vec!["Searched".cyan(), " the web".into()],
        };
        if !detail.is_empty() {
            spans.extend([separator.into(), detail.into()]);
        } else if !self.completed && header == "Searched the web" {
            spans.push("…".into());
        }
        spans.into()
    }

    fn display_single(&self, bullet: Span<'static>, width: u16) -> Vec<Line<'static>> {
        let (header, separator, detail) =
            web_search_action_label_and_detail(self.action.as_ref(), &self.query);
        let header_text = if !self.completed && detail.is_empty() {
            "Searching the web…"
        } else {
            header
        };
        let text: Text<'static> = if detail.is_empty() {
            Line::from(vec![header_text.bold()]).into()
        } else {
            Line::from(vec![header_text.bold(), separator.into(), detail.into()]).into()
        };
        PrefixedWrappedHistoryCell::new(text, vec![bullet, " ".into()], "  ").display_lines(width)
    }

    fn raw_line(&self) -> Line<'static> {
        let (header, separator, detail) =
            web_search_action_label_and_detail(self.action.as_ref(), &self.query);
        if detail.is_empty() {
            Line::from(header)
        } else {
            Line::from(format!("{header}{separator}{detail}"))
        }
    }
}

#[derive(Debug)]
pub(crate) struct WebSearchCell {
    calls: Vec<WebSearchCallEntry>,
    animations_enabled: bool,
}

impl WebSearchCell {
    pub(crate) fn new(
        call_id: String,
        query: String,
        action: Option<WebSearchAction>,
        animations_enabled: bool,
    ) -> Self {
        Self {
            calls: vec![WebSearchCallEntry {
                call_id,
                query,
                action,
                start_time: Instant::now(),
                completed: false,
                completed_at: None,
            }],
            animations_enabled,
        }
    }

    pub(crate) fn contains_call_id(&self, call_id: &str) -> bool {
        self.calls.iter().any(|call| call.call_id == call_id)
    }

    pub(crate) fn has_running_calls(&self) -> bool {
        self.calls.iter().any(|call| !call.completed)
    }

    /// Appends another web search call into this coalesced cell.
    pub(crate) fn add_call(
        &mut self,
        call_id: String,
        query: String,
        action: Option<WebSearchAction>,
    ) {
        if let Some(existing) = self.calls.iter_mut().find(|call| call.call_id == call_id) {
            if action.is_some() {
                existing.action = action;
            }
            if !query.is_empty() {
                existing.query = query;
            }
            return;
        }
        self.calls.push(WebSearchCallEntry {
            call_id,
            query,
            action,
            start_time: Instant::now(),
            completed: false,
            completed_at: None,
        });
    }

    pub(crate) fn complete_call(
        &mut self,
        call_id: &str,
        action: WebSearchAction,
        query: String,
    ) -> bool {
        let Some(call) = self.calls.iter_mut().find(|call| call.call_id == call_id) else {
            return false;
        };
        call.action = Some(action);
        call.query = query;
        call.completed = true;
        call.completed_at = Some(Instant::now());
        true
    }

    pub(crate) fn running_call_ids(&self) -> Vec<String> {
        self.calls
            .iter()
            .filter(|call| !call.completed)
            .map(|call| call.call_id.clone())
            .collect()
    }

    pub(crate) fn complete(&mut self) {
        let now = Instant::now();
        for call in &mut self.calls {
            if !call.completed {
                call.completed = true;
                call.completed_at = Some(now);
            }
        }
    }

    fn bullet_span(&self) -> Span<'static> {
        if self.has_running_calls() {
            let start_time = self
                .calls
                .iter()
                .find(|call| !call.completed)
                .map(|call| call.start_time);
            activity_indicator(
                start_time,
                MotionMode::from_animations_enabled(self.animations_enabled),
                ReducedMotionIndicator::StaticBullet,
            )
            .unwrap_or_else(|| "●".dim())
        } else {
            "●".dim()
        }
    }

    fn render_grouped(&self, width: u16, compact: bool) -> Vec<Line<'static>> {
        let total = self.calls.len();
        let bullet = self.bullet_span();
        let running = self.has_running_calls();
        let heading = if running {
            format!("Searching the web ({total} searches)…")
        } else {
            format!("Searched the web ({total} searches)")
        };
        let mut lines = vec![Line::from(vec![bullet, " ".into(), heading.bold()])];
        let wrap_width = usize::from(width).saturating_sub(4).max(1);

        let entries: Vec<&WebSearchCallEntry> = if compact && total > 3 {
            self.calls.iter().skip(total - 3).collect()
        } else {
            self.calls.iter().collect()
        };
        if compact && total > 3 {
            let omitted = total - 3;
            lines.push(Line::from(vec![
                "  └ ".dim(),
                format!("… +{omitted} earlier web searches (ctrl+t to expand)").dim(),
            ]));
        }
        for (idx, call) in entries.iter().enumerate() {
            let (_, _, detail) =
                web_search_action_label_and_detail(call.action.as_ref(), &call.query);
            let label = match call.action.as_ref() {
                Some(WebSearchAction::OpenPage { .. }) => format!("Open {detail}"),
                Some(WebSearchAction::FindInPage { .. }) => format!("Find {detail}"),
                _ if !detail.is_empty() => detail,
                _ => "Searching…".to_string(),
            };
            let entry_line = if call.completed {
                Line::from(label.dim())
            } else {
                Line::from(label)
            };
            let wrapped = adaptive_wrap_line(
                &entry_line,
                RtOptions::new(wrap_width)
                    .initial_indent("".into())
                    .subsequent_indent("".into()),
            );
            let first_prefix = if idx == 0 && !(compact && total > 3) {
                "  └ ".dim()
            } else {
                "    ".into()
            };
            lines.extend(prefix_lines(
                wrapped.iter().map(line_to_static).collect(),
                first_prefix,
                "    ".into(),
            ));
        }
        lines
    }
}

impl HistoryCell for WebSearchCell {
    fn display_lines(&self, width: u16) -> Vec<Line<'static>> {
        if let [single] = self.calls.as_slice() {
            single.display_single(self.bullet_span(), width)
        } else {
            self.render_grouped(width, /*compact*/ true)
        }
    }

    fn transcript_lines(&self, width: u16) -> Vec<Line<'static>> {
        if let [single] = self.calls.as_slice() {
            single.display_single(self.bullet_span(), width)
        } else {
            self.render_grouped(width, /*compact*/ false)
        }
    }

    fn raw_lines(&self) -> Vec<Line<'static>> {
        self.calls
            .iter()
            .map(WebSearchCallEntry::raw_line)
            .collect()
    }

    fn tool_activity(&self) -> Option<ToolActivity> {
        let count = self.calls.len();
        (count > 0).then_some(ToolActivity {
            call_count: count,
            web_searches: count,
            ..ToolActivity::default()
        })
    }

    fn tool_group_preview_lines(&self) -> Vec<Line<'static>> {
        self.calls
            .iter()
            .map(WebSearchCallEntry::preview_line)
            .collect()
    }

    fn tool_group_preview_is_active(&self) -> bool {
        self.has_running_calls()
    }

    fn tool_group_previews(&self) -> Vec<ToolPreview> {
        self.calls
            .iter()
            .map(|call| ToolPreview {
                line: call.preview_line(),
                running: !call.completed,
                completed_at: call.completed_at,
            })
            .collect()
    }

    fn tool_render_state(&self, now: Instant) -> ToolRenderState {
        ToolRenderState {
            running: self.has_running_calls(),
            next_expiry: self
                .calls
                .iter()
                .filter_map(|call| call.completed_at)
                .map(|at| at + TOOL_COMPLETION_RETENTION)
                .filter(|at| *at > now)
                .min(),
            ..ToolRenderState::default()
        }
    }

    fn transcript_animation_tick(&self) -> Option<u64> {
        if !self.animations_enabled || !self.has_running_calls() {
            return None;
        }
        let start_time = self
            .calls
            .iter()
            .find(|call| !call.completed)
            .map(|call| call.start_time)?;
        Some((start_time.elapsed().as_millis() / 50) as u64)
    }
}

pub(crate) fn new_active_web_search_call(
    call_id: String,
    query: String,
    animations_enabled: bool,
) -> WebSearchCell {
    WebSearchCell::new(call_id, query, /*action*/ None, animations_enabled)
}

pub(crate) fn new_web_search_call(
    call_id: String,
    query: String,
    action: WebSearchAction,
) -> WebSearchCell {
    let mut cell = WebSearchCell::new(
        call_id,
        query,
        Some(action),
        /*animations_enabled*/ false,
    );
    cell.complete();
    cell
}
