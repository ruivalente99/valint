use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::{backend::CrosstermBackend, Frame, Terminal};
use std::io::{self, stdout};
use std::path::{Path, PathBuf};
use std::time::Duration;
use valint::config::{
    render_config, validate_config, Config, DoctorIssue, InitOptions, InitPreset, ProjectDetection,
    CONFIG_FILE_NAME,
};
use valint::diagnostic::{Category, Severity, ALL_RULES};

const SPLIT_BREAKPOINT: u16 = 92;

#[derive(Debug, Clone)]
pub struct WizardResult {
    pub opts: InitOptions,
    pub generate_github_workflow: bool,
    pub show_xcode_snippet: bool,
}

#[derive(Debug, Clone)]
pub enum WizardOutcome {
    Completed(Box<WizardResult>),
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WizardStep {
    Preset = 0,
    Paths = 1,
    Categories = 2,
    Options = 3,
    Review = 4,
}

impl WizardStep {
    const ALL: [Self; 5] = [
        Self::Preset,
        Self::Paths,
        Self::Categories,
        Self::Options,
        Self::Review,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Preset => "Preset",
            Self::Paths => "Paths",
            Self::Categories => "Categories",
            Self::Options => "Options",
            Self::Review => "Review",
        }
    }

    fn from_index(idx: usize) -> Option<Self> {
        Self::ALL.get(idx).copied()
    }

    fn next(self) -> Option<Self> {
        Self::from_index(self as usize + 1)
    }

    fn prev(self) -> Option<Self> {
        if self as usize == 0 {
            None
        } else {
            Self::from_index(self as usize - 1)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPane {
    Wizard,
    Preview,
}

#[derive(Debug, Clone, Copy)]
struct Theme {
    accent_bold: Style,
    secondary: Style,
    ok: Style,
    warn: Style,
    err: Style,
    muted: Style,
    selected: Style,
    border_active: Style,
    border_inactive: Style,
    key_cap: Style,
}

impl Theme {
    fn new(use_color: bool) -> Self {
        if use_color {
            let swift_orange = Color::Rgb(240, 81, 56);
            Self {
                accent_bold: Style::default()
                    .fg(swift_orange)
                    .add_modifier(Modifier::BOLD),
                secondary: Style::default().fg(Color::Cyan),
                ok: Style::default().fg(Color::Green),
                warn: Style::default().fg(Color::Yellow),
                err: Style::default().fg(Color::Red),
                muted: Style::default().fg(Color::DarkGray),
                selected: Style::default()
                    .fg(Color::Black)
                    .bg(swift_orange)
                    .add_modifier(Modifier::BOLD),
                border_active: Style::default().fg(swift_orange),
                border_inactive: Style::default().fg(Color::DarkGray),
                key_cap: Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            }
        } else {
            Self {
                accent_bold: Style::default().add_modifier(Modifier::BOLD),
                secondary: Style::default(),
                ok: Style::default().add_modifier(Modifier::BOLD),
                warn: Style::default().add_modifier(Modifier::UNDERLINED),
                err: Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                muted: Style::default().add_modifier(Modifier::DIM),
                selected: Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
                border_active: Style::default().add_modifier(Modifier::BOLD),
                border_inactive: Style::default().add_modifier(Modifier::DIM),
                key_cap: Style::default().add_modifier(Modifier::BOLD),
            }
        }
    }
}

fn category_description(cat: Category) -> &'static str {
    match cat {
        Category::Design => "Spacing, padding, radius, tint band, raw colors",
        Category::I18n => "String catalog (.xcstrings) parity, stale & accents",
        Category::Strings => "Hardcoded UI copy, verbatim text, comment language",
        Category::Logs => "Raw print, log language, sensitive values, empty logs",
        Category::Swift => "Force-unwrap/try/cast, concurrency, complexity",
        Category::Numbers => "Unexplained numeric literals in source code",
        Category::Tests => "Empty tests, missing assertions, sleeps, skipped",
        Category::A11y => "Accessibility labels, silent charts, Dynamic Type",
        Category::Spec => "XcodeGen project.yml & bundle resource checks",
    }
}

fn category_rule_count(cat: Category) -> usize {
    ALL_RULES.iter().filter(|r| r.category == cat).count()
}

fn parse_csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}

#[derive(Debug)]
pub struct WizardState {
    pub root: PathBuf,
    pub detection: ProjectDetection,
    pub config_exists: bool,
    pub force: bool,
    pub use_color: bool,
    pub step: WizardStep,
    pub focus: FocusPane,
    pub opts: InitOptions,
    pub preset_index: usize,
    pub field_index: usize,
    pub sources_input: String,
    pub tests_input: String,
    pub languages_input: String,
    pub editing_text: bool,
    pub cursor_pos: usize,
    pub category_index: usize,
    pub option_index: usize,
    pub generate_github_workflow: bool,
    pub show_xcode_snippet: bool,
    pub allow_overwrite: bool,
    pub preview_scroll: u16,
    pub preview_toml: String,
    pub doctor_issues: Vec<DoctorIssue>,
    pub status_message: Option<String>,
}

impl WizardState {
    pub fn new(
        root: PathBuf,
        detection: ProjectDetection,
        force: bool,
        initial_preset: Option<InitPreset>,
        use_color: bool,
    ) -> Self {
        let preset = initial_preset.unwrap_or_else(|| detection.recommended_preset());
        let preset_index = InitPreset::ALL
            .iter()
            .position(|p| *p == preset)
            .unwrap_or(0);
        let opts = InitOptions::from_detection(&detection, preset);
        let config_exists = root.join(CONFIG_FILE_NAME).exists();
        let sources_input = opts.sources.join(", ");
        let tests_input = opts.tests.join(", ");
        let languages_input = opts.languages.join(", ");

        let mut state = Self {
            root,
            detection,
            config_exists,
            force,
            use_color,
            step: WizardStep::Preset,
            focus: FocusPane::Wizard,
            opts,
            preset_index,
            field_index: 0,
            sources_input,
            tests_input,
            languages_input,
            editing_text: false,
            cursor_pos: 0,
            category_index: 0,
            option_index: 0,
            generate_github_workflow: false,
            show_xcode_snippet: false,
            allow_overwrite: force || !config_exists,
            preview_scroll: 0,
            preview_toml: String::new(),
            doctor_issues: Vec::new(),
            status_message: None,
        };
        state.refresh_preview();
        state
    }

    pub fn refresh_preview(&mut self) {
        self.preview_toml = render_config(&self.opts);
        self.doctor_issues = match toml::from_str::<Config>(&self.preview_toml) {
            Ok(cfg) => validate_config(&self.root, &cfg),
            Err(e) => vec![DoctorIssue {
                severity: Severity::Error,
                message: format!("config parse error: {}", e),
            }],
        };
    }

    fn apply_preset_at(&mut self, index: usize) {
        let clamped = index.min(InitPreset::ALL.len() - 1);
        self.preset_index = clamped;
        let preset = InitPreset::ALL[clamped];
        self.opts.preset = preset;
        self.opts.enabled_categories = preset.default_categories(&self.detection);
        self.opts.strict = matches!(preset, InitPreset::Strict);
        self.refresh_preview();
    }

    fn active_input_mut(&mut self) -> &mut String {
        match self.field_index {
            0 => &mut self.sources_input,
            1 => &mut self.tests_input,
            _ => &mut self.languages_input,
        }
    }

    fn sync_inputs_to_opts(&mut self) {
        let sources = parse_csv(&self.sources_input);
        self.opts.sources = if sources.is_empty() {
            vec![".".to_string()]
        } else {
            sources
        };
        self.opts.tests = parse_csv(&self.tests_input);
        let langs = parse_csv(&self.languages_input);
        self.opts.languages = if langs.is_empty() {
            vec!["en".to_string()]
        } else {
            langs
        };
        self.refresh_preview();
    }

    fn option_count(&self) -> usize {
        if self.config_exists && !self.force {
            4
        } else {
            3
        }
    }

    fn toggle_current_option(&mut self) {
        match self.option_index {
            0 => {
                self.opts.strict = !self.opts.strict;
                self.refresh_preview();
            }
            1 => self.generate_github_workflow = !self.generate_github_workflow,
            2 => self.show_xcode_snippet = !self.show_xcode_snippet,
            3 if self.config_exists && !self.force => {
                self.allow_overwrite = !self.allow_overwrite;
            }
            _ => {}
        }
    }

    fn enabled_rule_count(&self) -> usize {
        ALL_RULES
            .iter()
            .filter(|r| self.opts.is_enabled(r.category))
            .count()
    }

    fn finish_result(&self) -> WizardResult {
        WizardResult {
            opts: self.opts.clone(),
            generate_github_workflow: self.generate_github_workflow,
            show_xcode_snippet: self.show_xcode_snippet,
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Option<WizardOutcome> {
        if key.kind != KeyEventKind::Press && key.kind != KeyEventKind::Repeat {
            return None;
        }

        // Ctrl+C always cancels immediately
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(WizardOutcome::Cancelled);
        }

        // Handle inline text editing on Step 2
        if self.editing_text {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => {
                    self.editing_text = false;
                    self.sync_inputs_to_opts();
                    if self.field_index == 0 && parse_csv(&self.sources_input).is_empty() {
                        self.status_message =
                            Some("Sources cannot be empty (defaulting to `.`).".to_string());
                    } else {
                        self.status_message = None;
                    }
                }
                KeyCode::Left => {
                    self.cursor_pos = self.cursor_pos.saturating_sub(1);
                }
                KeyCode::Right => {
                    let len = self.active_input_mut().chars().count();
                    self.cursor_pos = (self.cursor_pos + 1).min(len);
                }
                KeyCode::Home => {
                    self.cursor_pos = 0;
                }
                KeyCode::End => {
                    self.cursor_pos = self.active_input_mut().chars().count();
                }
                KeyCode::Backspace => {
                    if self.cursor_pos > 0 {
                        let cursor = self.cursor_pos;
                        let s = self.active_input_mut();
                        let byte_start = char_to_byte_idx(s, cursor - 1);
                        let byte_end = char_to_byte_idx(s, cursor);
                        s.replace_range(byte_start..byte_end, "");
                        self.cursor_pos -= 1;
                        self.sync_inputs_to_opts();
                    }
                }
                KeyCode::Delete => {
                    let cursor = self.cursor_pos;
                    let s = self.active_input_mut();
                    let len = s.chars().count();
                    if cursor < len {
                        let byte_start = char_to_byte_idx(s, cursor);
                        let byte_end = char_to_byte_idx(s, cursor + 1);
                        s.replace_range(byte_start..byte_end, "");
                        self.sync_inputs_to_opts();
                    }
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    let cursor = self.cursor_pos;
                    let s = self.active_input_mut();
                    let byte_idx = char_to_byte_idx(s, cursor);
                    s.insert(byte_idx, c);
                    self.cursor_pos += 1;
                    self.sync_inputs_to_opts();
                }
                _ => {}
            }
            return None;
        }

        // Global non-editing keys
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return Some(WizardOutcome::Cancelled),
            KeyCode::Tab => {
                self.focus = match self.focus {
                    FocusPane::Wizard => FocusPane::Preview,
                    FocusPane::Preview => FocusPane::Wizard,
                };
                return None;
            }
            KeyCode::PageDown => {
                self.scroll_preview_down(5);
                return None;
            }
            KeyCode::PageUp => {
                self.preview_scroll = self.preview_scroll.saturating_sub(5);
                return None;
            }
            KeyCode::Char(d @ '1'..='5') => {
                if let Some(target_step) = WizardStep::from_index((d as usize) - ('1' as usize)) {
                    self.step = target_step;
                    self.focus = FocusPane::Wizard;
                    self.status_message = None;
                }
                return None;
            }
            _ => {}
        }

        if self.focus == FocusPane::Preview {
            match key.code {
                KeyCode::Down | KeyCode::Char('j') => self.scroll_preview_down(1),
                KeyCode::Up | KeyCode::Char('k') => {
                    self.preview_scroll = self.preview_scroll.saturating_sub(1);
                }
                KeyCode::Home => self.preview_scroll = 0,
                KeyCode::Enter | KeyCode::Left => self.focus = FocusPane::Wizard,
                _ => {}
            }
            return None;
        }

        // Step-specific navigation & actions
        match self.step {
            WizardStep::Preset => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    let next = self.preset_index.saturating_sub(1);
                    self.apply_preset_at(next);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let next = (self.preset_index + 1).min(InitPreset::ALL.len() - 1);
                    self.apply_preset_at(next);
                }
                KeyCode::Enter | KeyCode::Right => {
                    self.step = WizardStep::Paths;
                    self.status_message = None;
                }
                _ => {}
            },
            WizardStep::Paths => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.field_index = self.field_index.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.field_index = (self.field_index + 1).min(2);
                }
                KeyCode::Char('e') | KeyCode::Char('i') => {
                    self.cursor_pos = self.active_input_mut().chars().count();
                    self.editing_text = true;
                    self.status_message = None;
                }
                KeyCode::Enter => {
                    self.step = WizardStep::Categories;
                    self.status_message = None;
                }
                KeyCode::Left | KeyCode::Backspace => {
                    if let Some(prev) = self.step.prev() {
                        self.step = prev;
                        self.status_message = None;
                    }
                }
                KeyCode::Right => {
                    if let Some(next) = self.step.next() {
                        self.step = next;
                        self.status_message = None;
                    }
                }
                _ => {}
            },
            WizardStep::Categories => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.category_index = self.category_index.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.category_index = (self.category_index + 1).min(Category::ALL.len() - 1);
                }
                KeyCode::Char(' ') => {
                    let cat = Category::ALL[self.category_index];
                    if let Some(pos) = self.opts.enabled_categories.iter().position(|c| *c == cat) {
                        self.opts.enabled_categories.remove(pos);
                    } else {
                        self.opts.enabled_categories.push(cat);
                    }
                    self.refresh_preview();
                }
                KeyCode::Char('a') => {
                    self.opts.enabled_categories = Category::ALL.to_vec();
                    self.refresh_preview();
                }
                KeyCode::Char('n') => {
                    self.opts.enabled_categories.clear();
                    self.refresh_preview();
                }
                KeyCode::Char('r') => {
                    self.opts.enabled_categories =
                        self.opts.preset.default_categories(&self.detection);
                    self.refresh_preview();
                }
                KeyCode::Left | KeyCode::Backspace => {
                    if let Some(prev) = self.step.prev() {
                        self.step = prev;
                        self.status_message = None;
                    }
                }
                KeyCode::Enter | KeyCode::Right => {
                    self.step = WizardStep::Options;
                    self.status_message = None;
                }
                _ => {}
            },
            WizardStep::Options => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.option_index = self.option_index.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let max_idx = self.option_count() - 1;
                    self.option_index = (self.option_index + 1).min(max_idx);
                }
                KeyCode::Char(' ') => {
                    self.toggle_current_option();
                }
                KeyCode::Left | KeyCode::Backspace => {
                    if let Some(prev) = self.step.prev() {
                        self.step = prev;
                        self.status_message = None;
                    }
                }
                KeyCode::Enter | KeyCode::Right => {
                    self.step = WizardStep::Review;
                    self.status_message = None;
                }
                _ => {}
            },
            WizardStep::Review => match key.code {
                KeyCode::Char('o') if self.config_exists && !self.force => {
                    self.allow_overwrite = !self.allow_overwrite;
                    self.status_message = None;
                }
                KeyCode::Left | KeyCode::Backspace => {
                    if let Some(prev) = self.step.prev() {
                        self.step = prev;
                        self.status_message = None;
                    }
                }
                KeyCode::Enter => {
                    if self.config_exists && !self.allow_overwrite {
                        self.status_message = Some(format!(
                            "{} already exists — press 'o' to allow overwriting.",
                            CONFIG_FILE_NAME
                        ));
                    } else {
                        return Some(WizardOutcome::Completed(Box::new(self.finish_result())));
                    }
                }
                _ => {}
            },
        }
        None
    }

    fn scroll_preview_down(&mut self, delta: u16) {
        let total = self.preview_toml.lines().count() as u16;
        let max_scroll = total.saturating_sub(5);
        self.preview_scroll = (self.preview_scroll + delta).min(max_scroll);
    }
}

fn highlight_toml_line<'a>(line: &'a str, theme: &Theme) -> Line<'a> {
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return Line::from("");
    }
    if trimmed.starts_with('#') {
        return Line::from(Span::styled(line, theme.muted));
    }
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        return Line::from(Span::styled(line, theme.accent_bold));
    }
    if let Some((key, rest)) = line.split_once(" = ") {
        let val_style = match rest.trim() {
            "true" => theme.ok,
            "false" => theme.err,
            s if s.starts_with('"') || s.starts_with('[') => theme.warn,
            _ => theme.secondary,
        };
        return Line::from(vec![
            Span::raw(key),
            Span::styled(" = ", theme.muted),
            Span::styled(rest, val_style),
        ]);
    }
    Line::from(Span::raw(line))
}

fn render_header(frame: &mut Frame, area: Rect, state: &WizardState, theme: &Theme) {
    let version = env!("CARGO_PKG_VERSION");
    let mut spans = vec![
        Span::styled(format!(" valint v{}", version), theme.accent_bold),
        Span::styled(" · ", theme.muted),
    ];
    for (idx, step) in WizardStep::ALL.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled(" › ", theme.muted));
        }
        let num = idx + 1;
        let label = if *step == state.step {
            format!("{} {}", num, step.title())
        } else if (*step as usize) < (state.step as usize) {
            format!("✓ {}", step.title())
        } else {
            format!("{} {}", num, step.title())
        };
        let style = if *step == state.step {
            theme.accent_bold
        } else if (*step as usize) < (state.step as usize) {
            theme.ok
        } else {
            theme.muted
        };
        spans.push(Span::styled(label, style));
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border_inactive);
    let paragraph = Paragraph::new(Line::from(spans)).block(block);
    frame.render_widget(paragraph, area);
}

fn render_preset_step(frame: &mut Frame, area: Rect, state: &WizardState, theme: &Theme) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(8), Constraint::Min(6)])
        .split(area);

    // Detected project card
    let mut info_lines = Vec::new();
    info_lines.push(Line::from(vec![
        Span::styled("Sources:   ", theme.muted),
        Span::raw(state.detection.sources.join(", ")),
    ]));
    info_lines.push(Line::from(vec![
        Span::styled("Tests:     ", theme.muted),
        Span::raw(if state.detection.tests.is_empty() {
            "(none detected)".to_string()
        } else {
            state.detection.tests.join(", ")
        }),
    ]));
    let catalog_summary = if state.detection.catalogs.is_empty() {
        "(none detected)".to_string()
    } else {
        format!(
            "{} catalog(s) · {}",
            state.detection.catalogs.len(),
            state.detection.detected_languages.join(", ")
        )
    };
    info_lines.push(Line::from(vec![
        Span::styled("Catalogs:  ", theme.muted),
        Span::raw(catalog_summary),
    ]));
    let mut proj_files = Vec::new();
    if state.detection.has_package_swift {
        proj_files.push("Package.swift");
    }
    if state.detection.spec_file.is_some() {
        proj_files.push("project.yml");
    }
    if let Some(ref pbx) = state.detection.pbxproj_file {
        proj_files.push(pbx.as_str());
    }
    info_lines.push(Line::from(vec![
        Span::styled("Project:   ", theme.muted),
        Span::raw(if proj_files.is_empty() {
            "(generic Swift directory)".to_string()
        } else {
            proj_files.join(", ")
        }),
    ]));
    if state.config_exists {
        info_lines.push(Line::from(vec![
            Span::styled("! ", theme.warn),
            Span::styled(
                format!("{} already exists in this directory", CONFIG_FILE_NAME),
                theme.warn,
            ),
        ]));
    }

    let info_block = Block::default()
        .title(Span::styled(" Detected Project ", theme.secondary))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border_inactive);
    frame.render_widget(
        Paragraph::new(info_lines)
            .block(info_block)
            .wrap(Wrap { trim: false }),
        chunks[0],
    );

    // Preset selector
    let recommended = state.detection.recommended_preset();
    let items: Vec<ListItem> = InitPreset::ALL
        .iter()
        .map(|preset| {
            let rec_tag = if *preset == recommended {
                " (recommended)"
            } else {
                ""
            };
            let lines = vec![
                Line::from(vec![
                    Span::styled(format!("  {}", preset.label()), theme.accent_bold),
                    Span::styled(rec_tag, theme.ok),
                ]),
                Line::from(Span::styled(
                    format!("    {}", preset.description()),
                    theme.muted,
                )),
            ];
            ListItem::new(lines)
        })
        .collect();

    let border_style = if state.focus == FocusPane::Wizard {
        theme.border_active
    } else {
        theme.border_inactive
    };
    let list = List::new(items)
        .block(
            Block::default()
                .title(Span::styled(" 1. Choose Preset ", theme.accent_bold))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border_style),
        )
        .highlight_style(theme.selected)
        .highlight_symbol("▸");
    let mut list_state = ListState::default();
    list_state.select(Some(state.preset_index));
    frame.render_stateful_widget(list, chunks[1], &mut list_state);
}

fn render_input_box(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    value: &str,
    selected: bool,
    cursor: Option<usize>,
    theme: &Theme,
) {
    let editing = cursor.is_some();
    let border_style = if editing {
        theme.accent_bold
    } else if selected {
        theme.border_active
    } else {
        theme.border_inactive
    };
    let title_label = if editing {
        format!(" {} (editing) ", title)
    } else {
        format!(" {} ", title)
    };
    let block = Block::default()
        .title(Span::styled(
            title_label,
            if selected {
                theme.accent_bold
            } else {
                theme.muted
            },
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border_style);

    let line = if let Some(cursor_pos) = cursor {
        let chars: Vec<char> = value.chars().collect();
        let clamped = cursor_pos.min(chars.len());
        let before: String = chars[..clamped].iter().collect();
        let cursor_ch = chars.get(clamped).copied().unwrap_or(' ');
        let after: String = if clamped < chars.len() {
            chars[clamped + 1..].iter().collect()
        } else {
            String::new()
        };
        Line::from(vec![
            Span::raw(before),
            Span::styled(cursor_ch.to_string(), theme.selected),
            Span::raw(after),
        ])
    } else if value.is_empty() {
        Line::from(Span::styled("(none)", theme.muted))
    } else {
        Line::from(Span::raw(value))
    };

    frame.render_widget(Paragraph::new(line).block(block), area);
}

fn path_status_line(root: &Path, raw_csv: &str, theme: &Theme) -> Line<'static> {
    let items = parse_csv(raw_csv);
    if items.is_empty() {
        return Line::from(Span::styled("  (no paths configured)", theme.muted));
    }
    let mut spans = vec![Span::raw("  ")];
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("  ", theme.muted));
        }
        let exists = item == "." || root.join(item).exists();
        if exists {
            spans.push(Span::styled(format!("✓ {}", item), theme.ok));
        } else {
            spans.push(Span::styled(format!("! {} (missing)", item), theme.warn));
        }
    }
    Line::from(spans)
}

fn render_paths_step(frame: &mut Frame, area: Rect, state: &WizardState, theme: &Theme) {
    let outer = Block::default()
        .title(Span::styled(
            " 2. Paths & Localization Languages ",
            theme.accent_bold,
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(if state.focus == FocusPane::Wizard {
            theme.border_active
        } else {
            theme.border_inactive
        });
    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(2),
            Constraint::Length(3),
            Constraint::Length(2),
            Constraint::Length(3),
            Constraint::Min(1),
        ])
        .split(inner);

    render_input_box(
        frame,
        chunks[0],
        "Sources (comma-separated)",
        &state.sources_input,
        state.field_index == 0,
        (state.editing_text && state.field_index == 0).then_some(state.cursor_pos),
        theme,
    );
    frame.render_widget(
        Paragraph::new(path_status_line(&state.root, &state.sources_input, theme)),
        chunks[1],
    );

    render_input_box(
        frame,
        chunks[2],
        "Tests (comma-separated)",
        &state.tests_input,
        state.field_index == 1,
        (state.editing_text && state.field_index == 1).then_some(state.cursor_pos),
        theme,
    );
    frame.render_widget(
        Paragraph::new(path_status_line(&state.root, &state.tests_input, theme)),
        chunks[3],
    );

    render_input_box(
        frame,
        chunks[4],
        "Languages (comma-separated)",
        &state.languages_input,
        state.field_index == 2,
        (state.editing_text && state.field_index == 2).then_some(state.cursor_pos),
        theme,
    );

    let hint = if state.editing_text {
        "Type to edit comma-separated values. Press Enter or Esc to commit."
    } else {
        "Press e (or i) to edit the selected field. Press Enter for next step."
    };
    let msg = state.status_message.as_deref().unwrap_or(hint);
    let msg_style = if state.status_message.is_some() {
        theme.warn
    } else {
        theme.muted
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(msg, msg_style))).wrap(Wrap { trim: true }),
        chunks[5],
    );
}

fn render_categories_step(frame: &mut Frame, area: Rect, state: &WizardState, theme: &Theme) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(6)])
        .split(area);

    let enabled_cats = state.opts.enabled_categories.len();
    let total_cats = Category::ALL.len();
    let enabled_rules = state.enabled_rule_count();
    let total_rules = ALL_RULES.len();

    let tally = Line::from(vec![
        Span::styled(
            format!(" {}/{} categories", enabled_cats, total_cats),
            theme.accent_bold,
        ),
        Span::styled(" · ", theme.muted),
        Span::styled(
            format!("{}/{} rules active", enabled_rules, total_rules),
            theme.secondary,
        ),
    ]);
    frame.render_widget(Paragraph::new(tally), chunks[0]);

    let items: Vec<ListItem> = Category::ALL
        .iter()
        .map(|cat| {
            let enabled = state.opts.is_enabled(*cat);
            let check = if enabled { "[x]" } else { "[ ]" };
            let check_style = if enabled { theme.ok } else { theme.muted };
            let count = category_rule_count(*cat);
            ListItem::new(vec![
                Line::from(vec![
                    Span::styled(format!(" {} ", check), check_style),
                    Span::styled(format!("{:<8}", cat.as_str()), theme.accent_bold),
                    Span::styled(format!(" ({} rules)", count), theme.muted),
                ]),
                Line::from(Span::styled(
                    format!("      {}", category_description(*cat)),
                    theme.muted,
                )),
            ])
        })
        .collect();

    let border_style = if state.focus == FocusPane::Wizard {
        theme.border_active
    } else {
        theme.border_inactive
    };
    let list = List::new(items)
        .block(
            Block::default()
                .title(Span::styled(" 3. Lint Categories ", theme.accent_bold))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border_style),
        )
        .highlight_style(theme.selected)
        .highlight_symbol("▸");
    let mut list_state = ListState::default();
    list_state.select(Some(state.category_index));
    frame.render_stateful_widget(list, chunks[1], &mut list_state);
}

fn render_options_step(frame: &mut Frame, area: Rect, state: &WizardState, theme: &Theme) {
    let mut rows: Vec<(bool, &str, &str)> = vec![
        (
            state.opts.strict,
            "Strict mode",
            "Treat warnings as errors during `valint check`",
        ),
        (
            state.generate_github_workflow,
            "Generate GitHub Actions workflow",
            "Creates .github/workflows/valint.yml for PR and push CI",
        ),
        (
            state.show_xcode_snippet,
            "Show Xcode Build Phase snippet",
            "Prints a Run Script phase favoring .valint/bin/valint",
        ),
    ];
    if state.config_exists && !state.force {
        rows.push((
            state.allow_overwrite,
            "Overwrite existing .valintconfig",
            "Replace the existing configuration file on disk",
        ));
    }

    let items: Vec<ListItem> = rows
        .into_iter()
        .map(|(checked, title, desc)| {
            let marker = if checked { "[x]" } else { "[ ]" };
            let marker_style = if checked { theme.ok } else { theme.muted };
            ListItem::new(vec![
                Line::from(vec![
                    Span::styled(format!(" {} ", marker), marker_style),
                    Span::styled(title, theme.accent_bold),
                ]),
                Line::from(Span::styled(format!("      {}", desc), theme.muted)),
            ])
        })
        .collect();

    let border_style = if state.focus == FocusPane::Wizard {
        theme.border_active
    } else {
        theme.border_inactive
    };
    let list = List::new(items)
        .block(
            Block::default()
                .title(Span::styled(" 4. Options & Extras ", theme.accent_bold))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border_style),
        )
        .highlight_style(theme.selected)
        .highlight_symbol("▸");
    let mut list_state = ListState::default();
    list_state.select(Some(state.option_index));
    frame.render_stateful_widget(list, area, &mut list_state);
}

fn render_review_step(frame: &mut Frame, area: Rect, state: &WizardState, theme: &Theme) {
    let mut lines = Vec::new();
    let cats: Vec<&str> = Category::ALL
        .iter()
        .copied()
        .filter(|c| state.opts.is_enabled(*c))
        .map(Category::as_str)
        .collect();

    lines.push(Line::from(vec![
        Span::styled("Target file:  ", theme.muted),
        Span::styled(
            state.root.join(CONFIG_FILE_NAME).display().to_string(),
            theme.accent_bold,
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("Preset:       ", theme.muted),
        Span::raw(state.opts.preset.label()),
    ]));
    lines.push(Line::from(vec![
        Span::styled("Strict mode:  ", theme.muted),
        Span::styled(
            if state.opts.strict { "true" } else { "false" },
            if state.opts.strict {
                theme.ok
            } else {
                theme.muted
            },
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("Categories:   ", theme.muted),
        Span::raw(if cats.is_empty() {
            "(none)".to_string()
        } else {
            cats.join(", ")
        }),
    ]));
    lines.push(Line::from(vec![
        Span::styled("Languages:    ", theme.muted),
        Span::raw(state.opts.languages.join(", ")),
    ]));
    if state.generate_github_workflow {
        lines.push(Line::from(vec![
            Span::styled("Extra file:   ", theme.muted),
            Span::styled(".github/workflows/valint.yml", theme.secondary),
        ]));
    }
    if state.show_xcode_snippet {
        lines.push(Line::from(vec![
            Span::styled("Snippet:      ", theme.muted),
            Span::styled("Xcode Build Phase (shown after write)", theme.secondary),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Doctor pre-flight:",
        theme.secondary,
    )));
    if state.doctor_issues.is_empty() {
        lines.push(Line::from(Span::styled(
            "  ✓ Doctor check passed — 0 issues",
            theme.ok,
        )));
    } else {
        for issue in &state.doctor_issues {
            let (tag, style) = match issue.severity {
                Severity::Error => ("✗", theme.err),
                Severity::Warning => ("!", theme.warn),
                Severity::Info | Severity::Off => ("i", theme.secondary),
            };
            lines.push(Line::from(vec![
                Span::styled(format!("  {} ", tag), style),
                Span::raw(&issue.message),
            ]));
        }
    }

    lines.push(Line::from(""));
    if state.config_exists && !state.allow_overwrite {
        lines.push(Line::from(Span::styled(
            format!(
                "! {} already exists. Press 'o' to allow overwriting.",
                CONFIG_FILE_NAME
            ),
            theme.warn,
        )));
    } else {
        lines.push(Line::from(Span::styled(
            format!("[Enter] Write {}", CONFIG_FILE_NAME),
            theme.ok,
        )));
    }

    if let Some(ref msg) = state.status_message {
        lines.push(Line::from(Span::styled(msg.as_str(), theme.warn)));
    }

    let block = Block::default()
        .title(Span::styled(" 5. Review & Create ", theme.accent_bold))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(if state.focus == FocusPane::Wizard {
            theme.border_active
        } else {
            theme.border_inactive
        });
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn render_preview_pane(frame: &mut Frame, area: Rect, state: &WizardState, theme: &Theme) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(5), Constraint::Length(3)])
        .split(area);

    let border_style = if state.focus == FocusPane::Preview {
        theme.border_active
    } else {
        theme.border_inactive
    };

    let preview_lines: Vec<Line> = state
        .preview_toml
        .lines()
        .map(|l| highlight_toml_line(l, theme))
        .collect();

    let preview_block = Block::default()
        .title(Span::styled(
            format!(" Live {} Preview ", CONFIG_FILE_NAME),
            theme.secondary,
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border_style);

    let preview = Paragraph::new(preview_lines)
        .block(preview_block)
        .scroll((state.preview_scroll, 0));
    frame.render_widget(preview, chunks[0]);

    let errors = state
        .doctor_issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .count();
    let warnings = state
        .doctor_issues
        .iter()
        .filter(|i| i.severity == Severity::Warning)
        .count();

    let (doctor_text, doctor_style) = if state.doctor_issues.is_empty() {
        ("✓ Doctor: valid".to_string(), theme.ok)
    } else if errors > 0 {
        (
            format!("✗ Doctor: {} error(s), {} warning(s)", errors, warnings),
            theme.err,
        )
    } else {
        (format!("! Doctor: {} warning(s)", warnings), theme.warn)
    };

    let doctor_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(doctor_style);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(doctor_text, doctor_style))).block(doctor_block),
        chunks[1],
    );
}

fn key_hint<'a>(key: &'a str, label: &'a str, theme: &Theme) -> Vec<Span<'a>> {
    vec![
        Span::styled(key, theme.key_cap),
        Span::styled(format!(" {}  ", label), theme.muted),
    ]
}

fn render_footer(frame: &mut Frame, area: Rect, state: &WizardState, theme: &Theme) {
    let mut spans = Vec::new();
    if state.editing_text {
        spans.extend(key_hint("←/→", "Move", theme));
        spans.extend(key_hint("Enter/Esc", "Done editing", theme));
        spans.extend(key_hint("Ctrl+C", "Cancel", theme));
    } else if state.focus == FocusPane::Preview {
        spans.extend(key_hint("↑/↓/PgUp/PgDn", "Scroll", theme));
        spans.extend(key_hint("Tab/Enter", "Back to wizard", theme));
        spans.extend(key_hint("q/Esc", "Cancel", theme));
    } else {
        match state.step {
            WizardStep::Preset => {
                spans.extend(key_hint("↑/↓", "Preset", theme));
                spans.extend(key_hint("Enter", "Next", theme));
            }
            WizardStep::Paths => {
                spans.extend(key_hint("↑/↓", "Field", theme));
                spans.extend(key_hint("e", "Edit", theme));
                spans.extend(key_hint("Enter", "Next", theme));
                spans.extend(key_hint("←", "Back", theme));
            }
            WizardStep::Categories => {
                spans.extend(key_hint("Space", "Toggle", theme));
                spans.extend(key_hint("a", "All", theme));
                spans.extend(key_hint("n", "None", theme));
                spans.extend(key_hint("r", "Reset", theme));
                spans.extend(key_hint("Enter", "Next", theme));
            }
            WizardStep::Options => {
                spans.extend(key_hint("Space", "Toggle", theme));
                spans.extend(key_hint("Enter", "Next", theme));
                spans.extend(key_hint("←", "Back", theme));
            }
            WizardStep::Review => {
                if state.config_exists && !state.allow_overwrite {
                    spans.extend(key_hint("o", "Allow overwrite", theme));
                }
                spans.extend(key_hint("Enter", "Write config", theme));
                spans.extend(key_hint("←", "Back", theme));
            }
        }
        spans.extend(key_hint("Tab", "Preview", theme));
        spans.extend(key_hint("1-5", "Jump", theme));
        spans.extend(key_hint("q/Esc", "Cancel", theme));
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border_inactive);
    frame.render_widget(
        Paragraph::new(Line::from(spans))
            .block(block)
            .wrap(Wrap { trim: true }),
        area,
    );
}

pub fn render(frame: &mut Frame, state: &WizardState) {
    let theme = Theme::new(state.use_color);
    let area = frame.area();

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(3),
        ])
        .split(area);

    render_header(frame, outer[0], state, &theme);

    let render_step = |frame: &mut Frame, target: Rect| match state.step {
        WizardStep::Preset => render_preset_step(frame, target, state, &theme),
        WizardStep::Paths => render_paths_step(frame, target, state, &theme),
        WizardStep::Categories => render_categories_step(frame, target, state, &theme),
        WizardStep::Options => render_options_step(frame, target, state, &theme),
        WizardStep::Review => render_review_step(frame, target, state, &theme),
    };

    if area.width >= SPLIT_BREAKPOINT {
        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(outer[1]);
        render_step(frame, panes[0]);
        render_preview_pane(frame, panes[1], state, &theme);
    } else if state.focus == FocusPane::Preview {
        render_preview_pane(frame, outer[1], state, &theme);
    } else {
        render_step(frame, outer[1]);
    }

    render_footer(frame, outer[2], state, &theme);
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut out = stdout();
        execute!(out, EnterAlternateScreen)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(stdout(), LeaveAlternateScreen);
        let _ = execute!(stdout(), ratatui::crossterm::cursor::Show);
    }
}

pub fn run_init_tui(
    root: &Path,
    detection: &ProjectDetection,
    force: bool,
    initial_preset: Option<InitPreset>,
    use_color: bool,
) -> io::Result<WizardOutcome> {
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(stdout(), LeaveAlternateScreen);
        let _ = execute!(stdout(), ratatui::crossterm::cursor::Show);
        prev_hook(info);
    }));

    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(stdout());
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let mut state = WizardState::new(
        root.to_path_buf(),
        detection.clone(),
        force,
        initial_preset,
        use_color,
    );

    let outcome = loop {
        terminal.draw(|f| render(f, &state))?;
        if event::poll(Duration::from_millis(100))? {
            if let Event::Key(key) = event::read()? {
                if let Some(res) = state.handle_key(key) {
                    break res;
                }
            }
        }
    };

    drop(terminal);
    drop(_guard);
    let _ = std::panic::take_hook();
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn sample_detection() -> ProjectDetection {
        ProjectDetection {
            sources: vec!["App".to_string()],
            tests: vec!["Tests".to_string()],
            catalogs: vec!["App/Resources/Localizable.xcstrings".to_string()],
            detected_languages: vec!["en".to_string(), "pt".to_string()],
            spec_file: Some("project.yml".to_string()),
            pbxproj_file: None,
            has_package_swift: false,
        }
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn wizard_navigation_and_jump() {
        let root = std::env::temp_dir().join(format!("valint-tui-nav-{}", std::process::id()));
        let mut state = WizardState::new(root, sample_detection(), false, None, true);
        assert_eq!(state.step, WizardStep::Preset);

        state.handle_key(key(KeyCode::Enter));
        assert_eq!(state.step, WizardStep::Paths);

        state.handle_key(key(KeyCode::Char('4')));
        assert_eq!(state.step, WizardStep::Options);

        state.handle_key(key(KeyCode::Left));
        assert_eq!(state.step, WizardStep::Categories);

        state.handle_key(key(KeyCode::Char('5')));
        assert_eq!(state.step, WizardStep::Review);

        let cancelled = state.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(matches!(cancelled, Some(WizardOutcome::Cancelled)));
    }

    #[test]
    fn preset_switching_updates_opts_and_preview() {
        let root = std::env::temp_dir().join(format!("valint-tui-preset-{}", std::process::id()));
        let mut state = WizardState::new(root, sample_detection(), false, None, true);
        assert!(!state.opts.strict);
        assert!(state.preview_toml.contains("preset: standard"));

        state.handle_key(key(KeyCode::Down));
        assert_eq!(state.opts.preset, InitPreset::Strict);
        assert!(state.opts.strict);
        assert!(state.preview_toml.contains("preset: strict"));
        assert!(state.preview_toml.contains("strict = true"));
    }

    #[test]
    fn path_editing_updates_opts_live() {
        let root = std::env::temp_dir().join(format!("valint-tui-paths-{}", std::process::id()));
        let mut state = WizardState::new(root, sample_detection(), false, None, true);
        state.handle_key(key(KeyCode::Char('2')));
        assert_eq!(state.step, WizardStep::Paths);

        state.handle_key(key(KeyCode::Char('e')));
        assert!(state.editing_text);
        for c in ",Widget".chars() {
            state.handle_key(key(KeyCode::Char(c)));
        }
        state.handle_key(key(KeyCode::Enter));
        assert!(!state.editing_text);
        assert_eq!(state.opts.sources, vec!["App", "Widget"]);
        assert!(state.preview_toml.contains("\"Widget\""));
    }

    #[test]
    fn category_toggles_and_reset() {
        let root = std::env::temp_dir().join(format!("valint-tui-cats-{}", std::process::id()));
        let mut state = WizardState::new(root, sample_detection(), false, None, true);
        state.handle_key(key(KeyCode::Char('3')));
        let initial_len = state.opts.enabled_categories.len();
        assert_eq!(initial_len, Category::ALL.len());

        state.handle_key(key(KeyCode::Char(' ')));
        assert_eq!(state.opts.enabled_categories.len(), initial_len - 1);

        state.handle_key(key(KeyCode::Char('n')));
        assert!(state.opts.enabled_categories.is_empty());

        state.handle_key(key(KeyCode::Char('a')));
        assert_eq!(state.opts.enabled_categories.len(), Category::ALL.len());

        state.handle_key(key(KeyCode::Char('n')));
        state.handle_key(key(KeyCode::Char('r')));
        assert_eq!(state.opts.enabled_categories.len(), Category::ALL.len());
    }

    #[test]
    fn overwrite_guard_blocks_until_confirmed() {
        let root =
            std::env::temp_dir().join(format!("valint-tui-overwrite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(CONFIG_FILE_NAME), "# existing\n").unwrap();

        let mut state = WizardState::new(root.clone(), sample_detection(), false, None, false);
        assert!(state.config_exists);
        assert!(!state.allow_overwrite);

        state.handle_key(key(KeyCode::Char('5')));
        assert!(state.handle_key(key(KeyCode::Enter)).is_none());
        assert!(state.status_message.is_some());

        state.handle_key(key(KeyCode::Char('o')));
        assert!(state.allow_overwrite);
        let done = state.handle_key(key(KeyCode::Enter));
        assert!(matches!(done, Some(WizardOutcome::Completed(_))));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn render_all_steps_wide_and_narrow_with_and_without_color() {
        let root = std::env::temp_dir().join(format!("valint-tui-render-{}", std::process::id()));
        for color in [true, false] {
            for (w, h) in [(120u16, 36u16), (70u16, 24u16)] {
                let mut state =
                    WizardState::new(root.clone(), sample_detection(), false, None, color);
                let backend = TestBackend::new(w, h);
                let mut terminal = Terminal::new(backend).unwrap();
                for step in WizardStep::ALL {
                    state.step = step;
                    state.focus = FocusPane::Wizard;
                    terminal.draw(|f| render(f, &state)).unwrap();
                }
                state.focus = FocusPane::Preview;
                terminal.draw(|f| render(f, &state)).unwrap();
            }
        }
    }
}
