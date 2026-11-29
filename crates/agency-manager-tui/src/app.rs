//! Dashboard state and key handling.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use promptui_core::input::Input;
use promptui_core::theme::Theme;
use promptui_core::widgets::notice::NoticeLevel;
use promptui_core::widgets::spinner::{Spinner, SpinnerStyle};
use promptui_core::widgets::text_field::{TextField, TextFieldAction};

use agency_manager_core::Kind;
use agency_manager_core::git::Upstream;
use agency_manager_core::install::LinkState;
use agency_manager_core::ops::{self, Context, RemoveOptions, UpstreamGroup};
use agency_manager_core::registry::Registry;
use agency_manager_core::status::AssetStatus;
use agency_manager_core::wizard::{Answer, State as WizardState};

use ratatui::crossterm::event::{KeyEvent, KeyEventKind};

use crate::notice::Notice;
use crate::viewer::Viewer;
use crate::wizard::{WizardAction, WizardPrompt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Filter,
    Form,
    Confirm,
    Help,
    Init,
    Upstreams,
    Viewer,
}

/// A dashboard tab. `All` is the aggregate of the three asset kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    All,
    Skills,
    Plugins,
    Agents,
}

impl Tab {
    /// Tab order, as shown from left to right.
    pub const ALL: [Tab; 4] = [Tab::All, Tab::Skills, Tab::Plugins, Tab::Agents];

    pub fn label(self) -> &'static str {
        match self {
            Tab::All => "All",
            Tab::Skills => "Skills",
            Tab::Plugins => "Plugins",
            Tab::Agents => "Agents",
        }
    }

    /// The kind whose rows the tab shows, or `None` for all kinds.
    pub fn kind(self) -> Option<Kind> {
        match self {
            Tab::All => None,
            Tab::Skills => Some(Kind::Skill),
            Tab::Plugins => Some(Kind::Plugin),
            Tab::Agents => Some(Kind::Agent),
        }
    }

    pub fn next(self) -> Self {
        match self {
            Tab::All => Tab::Skills,
            Tab::Skills => Tab::Plugins,
            Tab::Plugins => Tab::Agents,
            Tab::Agents => Tab::All,
        }
    }

    pub fn previous(self) -> Self {
        match self {
            Tab::All => Tab::Agents,
            Tab::Skills => Tab::All,
            Tab::Plugins => Tab::Skills,
            Tab::Agents => Tab::Plugins,
        }
    }
}

/// Registered and unregistered asset counts for one tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TabCounts {
    pub vendored: usize,
    pub authored: usize,
    pub unregistered: usize,
    pub repo: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Toggle,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub label: &'static str,
    pub placeholder: &'static str,
    pub value: String,
    pub kind: FieldKind,
}

impl Field {
    fn text(label: &'static str, placeholder: &'static str) -> Self {
        Self {
            label,
            placeholder,
            value: String::new(),
            kind: FieldKind::Text,
        }
    }

    fn switch(label: &'static str, placeholder: &'static str, on: bool) -> Self {
        Self {
            label,
            placeholder,
            value: if on { "y" } else { "n" }.to_string(),
            kind: FieldKind::Toggle,
        }
    }

    fn is_toggle(&self) -> bool {
        self.kind == FieldKind::Toggle
    }

    pub fn is_on(&self) -> bool {
        matches!(
            self.value.trim().to_ascii_lowercase().as_str(),
            "y" | "yes" | "true" | "1"
        )
    }

    fn toggle(&mut self) {
        self.value = if self.is_on() { "n" } else { "y" }.to_string();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormKind {
    Add,
    New,
    Adopt,
}

#[derive(Debug, Clone)]
pub struct Form {
    pub title: &'static str,
    pub kind: FormKind,
    pub fields: Vec<Field>,
    pub active: usize,
    pub hint: &'static str,
}

#[derive(Debug, Clone)]
pub enum Submission {
    Add {
        repo: String,
        path: String,
        kinds: Vec<Kind>,
        as_id: Option<String>,
        branch: Option<String>,
        rev: Option<String>,
        link: bool,
    },
    New {
        kind: Kind,
        id: String,
        description: String,
    },
    Adopt {
        kind: Option<Kind>,
        id: String,
        from: Option<PathBuf>,
    },
}

#[derive(Debug, Clone)]
pub enum ConfirmAction {
    Remove { kind: Kind, id: String },
    UpdateAll,
    SyncAll,
    InstallAll,
    Uninstall { kind: Kind, id: String },
    UnlinkUpstream(String),
    Wizard(WizardPrompt),
}

#[derive(Debug, Clone)]
pub struct Confirm {
    pub prompt: String,
    pub action: ConfirmAction,
    pub return_mode: Mode,
}

enum WorkerEvent {
    Refreshed(Result<Vec<AssetStatus>, String>),
    Action {
        level: NoticeLevel,
        message: String,
        refresh: bool,
    },
}

/// An in-flight network operation, shown as a label and an indeterminate meter.
#[derive(Debug, Clone)]
pub struct NetworkActivity {
    pub label: String,
    pub started: Instant,
    pub frame: u64,
}

impl NetworkActivity {
    fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            started: Instant::now(),
            frame: 0,
        }
    }

    pub fn elapsed_secs(&self) -> u64 {
        self.started.elapsed().as_secs()
    }
}

pub struct App {
    pub ctx: Context,
    pub registry: Option<Registry>,
    pub statuses: Vec<AssetStatus>,
    pub selected: usize,
    pub tab: Tab,
    pub mode: Mode,
    pub theme: Theme,
    pub notice: Notice,
    pub spinner: Spinner,
    pub busy: bool,
    pub network: Option<NetworkActivity>,
    pub filter: TextField,
    pub filter_text: String,
    pub form: Option<Form>,
    pub confirm: Option<Confirm>,
    pub viewer: Option<Viewer>,
    pub upstreams: Vec<UpstreamGroup>,
    pub upstream_selected: usize,
    pub should_quit: bool,
    worker: Option<Receiver<WorkerEvent>>,
    pending_edit: Option<PathBuf>,
    wizard_deferred: BTreeSet<&'static str>,
}

impl App {
    pub fn new(ctx: Context) -> Self {
        let theme = Theme::default();
        let mut filter = TextField::new(theme);
        filter.set_min_height(1);
        filter.set_max_height(1);
        filter.set_padding(promptui_core::widgets::padding::Padding::uniform(0));
        filter.set_focused(false);

        let mut app = Self {
            ctx,
            registry: None,
            statuses: Vec::new(),
            selected: 0,
            tab: Tab::All,
            mode: Mode::Normal,
            theme,
            notice: Notice::new(theme),
            spinner: Spinner::new(SpinnerStyle::BREATHING_DOT),
            busy: false,
            network: None,
            filter,
            filter_text: String::new(),
            form: None,
            confirm: None,
            viewer: None,
            upstreams: Vec::new(),
            upstream_selected: 0,
            should_quit: false,
            worker: None,
            pending_edit: None,
            wizard_deferred: BTreeSet::new(),
        };
        app.reload();
        app.maybe_ask_wizard();
        app
    }

    pub fn reload(&mut self) {
        if !self.ctx.paths.registry().exists() {
            self.registry = None;
            self.statuses.clear();
            self.mode = Mode::Init;
            return;
        }

        match Registry::load(&self.ctx.paths.registry()) {
            Ok(registry) => {
                let selected = self
                    .selected_status()
                    .map(|status| (status.kind, status.id.clone()));
                match ops::list(&self.ctx, &registry, &[], &[], false, false) {
                    Ok(statuses) => {
                        self.statuses = statuses;
                        self.registry = Some(registry);
                        if self.mode == Mode::Init {
                            self.mode = Mode::Normal;
                        }
                        if let Some((kind, id)) = selected
                            && let Some(index) = self.visible_indices().into_iter().position(|i| {
                                self.statuses
                                    .get(i)
                                    .is_some_and(|status| status.kind == kind && status.id == id)
                            })
                        {
                            self.selected = index;
                        }
                        self.clamp_selection();
                    }
                    Err(e) => self.error(format!("could not list assets: {e}")),
                }
            }
            Err(e) => self.error(format!("could not load registry: {e}")),
        }
    }

    /// Check upstream state in the background.
    pub fn refresh(&mut self) {
        self.start_refresh(false);
    }

    fn refresh_quietly(&mut self) {
        self.start_refresh(true);
    }

    fn start_refresh(&mut self, quiet: bool) {
        if self.busy || self.registry.is_none() {
            return;
        }
        let ctx = self.ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.busy = true;
        self.spinner.start();
        self.network = Some(NetworkActivity::new("checking upstream"));
        if !quiet {
            self.notice.show(NoticeLevel::Info, "checking upstream…");
        }
        std::thread::spawn(move || {
            let result = Registry::load(&ctx.paths.registry())
                .and_then(|registry| ops::list(&ctx, &registry, &[], &[], true, false))
                .map_err(|e| e.to_string());
            let _ = tx.send(WorkerEvent::Refreshed(result));
        });
        self.worker = Some(rx);
    }

    /// Run a possibly-slow task off the UI thread. `network` controls whether
    /// the fetch meter is shown.
    fn spawn_action<F>(&mut self, label: impl Into<String>, network: bool, task: F)
    where
        F: FnOnce(&Context) -> (NoticeLevel, String, bool) + Send + 'static,
    {
        self.spawn_action_with(false, label, network, task);
    }

    /// Like [`Self::spawn_action`], but may supersede a background refresh.
    ///
    /// Adding a repository should never be refused just because an upstream
    /// check is still running; the check only reads, so dropping it is safe.
    fn spawn_action_urgent<F>(&mut self, label: impl Into<String>, network: bool, task: F)
    where
        F: FnOnce(&Context) -> (NoticeLevel, String, bool) + Send + 'static,
    {
        self.spawn_action_with(true, label, network, task);
    }

    fn spawn_action_with<F>(
        &mut self,
        urgent: bool,
        label: impl Into<String>,
        network: bool,
        task: F,
    ) where
        F: FnOnce(&Context) -> (NoticeLevel, String, bool) + Send + 'static,
    {
        let refreshing = self
            .network
            .as_ref()
            .is_some_and(|network| network.label == "checking upstream");
        if self.busy && (!urgent || !refreshing) {
            self.notice
                .show(NoticeLevel::Warn, "still working; try again in a moment");
            return;
        }
        let ctx = self.ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.busy = true;
        self.spinner.start();
        self.network = network.then(|| NetworkActivity::new(label));
        std::thread::spawn(move || {
            let (level, message, refresh) = task(&ctx);
            let _ = tx.send(WorkerEvent::Action {
                level,
                message,
                refresh,
            });
        });
        self.worker = Some(rx);
    }

    /// Apply a completed refresh without trusting its snapshot of local state.
    ///
    /// The refresh runs on a worker thread while the user may install or remove
    /// assets. Its link states are therefore a snapshot from before those
    /// changes. Re-read the local inventory and keep only the upstream data,
    /// which is what the refresh actually contributes.
    fn apply_refreshed(&mut self, refreshed: Vec<AssetStatus>) {
        let upstream: Vec<((Kind, String), Option<Upstream>)> = refreshed
            .into_iter()
            .map(|status| ((status.kind, status.id), status.upstream))
            .collect();
        self.reload();
        for status in &mut self.statuses {
            if let Some((_, upstream)) = upstream
                .iter()
                .find(|((kind, id), _)| kind == &status.kind && id == &status.id)
            {
                status.upstream = upstream.clone();
            }
        }
    }

    pub fn tick(&mut self) {
        self.spinner.tick();
        self.notice.tick();
        if let Some(network) = &mut self.network {
            network.frame = network.frame.wrapping_add(1);
        }
        self.poll_worker();
    }

    fn finish_worker(&mut self) {
        self.busy = false;
        self.spinner.stop();
        self.network = None;
        self.worker = None;
    }

    fn poll_worker(&mut self) {
        let Some(receiver) = &self.worker else {
            return;
        };
        match receiver.try_recv() {
            Ok(WorkerEvent::Refreshed(Ok(statuses))) => {
                self.finish_worker();
                self.apply_refreshed(statuses);
            }
            Ok(WorkerEvent::Refreshed(Err(message))) => {
                self.finish_worker();
                self.notice.show(NoticeLevel::Error, message);
            }
            Ok(WorkerEvent::Action {
                level,
                message,
                refresh,
            }) => {
                self.finish_worker();
                self.notice.show(level, message);
                self.reload();
                if refresh && self.registry.is_some() {
                    self.refresh_quietly();
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.finish_worker(),
        }
    }

    pub fn visible_indices(&self) -> Vec<usize> {
        let needle = self.filter_text.to_lowercase();
        let tab_kind = self.tab.kind();
        self.statuses
            .iter()
            .enumerate()
            .filter(|(_, status)| {
                if let Some(kind) = tab_kind
                    && status.kind != kind
                {
                    return false;
                }
                if needle.is_empty() {
                    return true;
                }
                let haystack = format!(
                    "{} {} {} {} {} {}",
                    status.kind,
                    status.id,
                    status.logical_name(),
                    status.source,
                    status.description.as_deref().unwrap_or(""),
                    match &status.origin {
                        agency_manager_core::registry::Origin::Vendored { repo, path, .. }
                        | agency_manager_core::registry::Origin::Repo { repo, path, .. } => {
                            format!("{repo} {path}")
                        }
                        agency_manager_core::registry::Origin::Authored => String::new(),
                    }
                )
                .to_lowercase();
                haystack.contains(&needle)
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// Count the registered, unregistered and repository assets in a tab.
    pub fn tab_counts(&self, tab: Tab) -> TabCounts {
        let mut counts = TabCounts::default();
        for status in &self.statuses {
            if let Some(kind) = tab.kind()
                && status.kind != kind
            {
                continue;
            }
            if !status.registered {
                counts.unregistered += 1;
            } else if status.is_repo() {
                counts.repo += 1;
            } else if status.is_vendored() {
                counts.vendored += 1;
            } else {
                counts.authored += 1;
            }
        }
        counts
    }

    /// A tab label with counts, e.g. `All (3 vendored, 2 authored)`.
    pub fn tab_label(&self, tab: Tab) -> String {
        let counts = self.tab_counts(tab);
        let mut label = format!(
            "{} ({} vendored, {} authored",
            tab.label(),
            counts.vendored,
            counts.authored
        );
        if counts.unregistered > 0 {
            label.push_str(&format!(", {} unregistered", counts.unregistered));
        }
        if counts.repo > 0 {
            label.push_str(&format!(", {} repo", counts.repo));
        }
        label.push(')');
        label
    }

    /// Every tab and its label, in display order.
    pub fn tab_labels(&self) -> Vec<(Tab, String)> {
        Tab::ALL
            .into_iter()
            .map(|tab| (tab, self.tab_label(tab)))
            .collect()
    }

    pub fn selected_status(&self) -> Option<&AssetStatus> {
        let visible = self.visible_indices();
        visible
            .get(self.selected)
            .and_then(|index| self.statuses.get(*index))
    }

    fn clamp_selection(&mut self) {
        let len = self.visible_indices().len();
        if len == 0 {
            self.selected = 0;
        } else if self.selected >= len {
            self.selected = len - 1;
        }
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.visible_indices().len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        let next = self.selected as isize + delta;
        self.selected = next.clamp(0, len as isize - 1) as usize;
    }

    fn move_to(&mut self, end: bool) {
        let len = self.visible_indices().len();
        self.selected = if end { len.saturating_sub(1) } else { 0 };
    }

    /// The kinds an "all" operation covers: the active tab, or every kind.
    fn scope(&self) -> Vec<Kind> {
        self.tab
            .kind()
            .map(|kind| vec![kind])
            .unwrap_or_else(|| Kind::ALL.to_vec())
    }

    /// Switch tabs and reset the selected row to the top of the new tab.
    fn cycle_tab(&mut self, next: bool) {
        self.tab = if next {
            self.tab.next()
        } else {
            self.tab.previous()
        };
        self.selected = 0;
        self.clamp_selection();
    }

    /// The kind filter for a single selected asset.
    fn selected_scope(&self) -> Option<Vec<Kind>> {
        self.selected_status().map(|status| vec![status.kind])
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return;
        }
        let input = Input::from(key);

        match self.mode {
            Mode::Normal => self.handle_normal(input),
            Mode::Filter => self.handle_filter(input),
            Mode::Form => self.handle_form(input),
            Mode::Confirm => self.handle_confirm(input),
            Mode::Help => self.mode = Mode::Normal,
            Mode::Upstreams => self.handle_upstreams(input),
            Mode::Viewer => self.handle_viewer(input),
            Mode::Init => match input {
                Input::Char('i') => self.perform_init(),
                Input::Char('q') | Input::Esc => self.should_quit = true,
                _ => {}
            },
        }
    }

    fn handle_normal(&mut self, input: Input) {
        match input {
            Input::Char('q') | Input::Esc => self.should_quit = true,
            Input::Char('?') => self.mode = Mode::Help,
            Input::Char('/') => {
                self.mode = Mode::Filter;
                self.filter.set_focused(true);
                self.filter_text = self.filter.content();
            }
            Input::Tab => self.cycle_tab(true),
            Input::Char('r') => self.refresh(),
            Input::Char('j') | Input::Down => self.move_selection(1),
            Input::Char('k') | Input::Up => self.move_selection(-1),
            Input::Char('g') | Input::Home => self.move_to(false),
            Input::Char('G') | Input::End => self.move_to(true),
            Input::PageDown => self.move_selection(10),
            Input::PageUp => self.move_selection(-10),
            Input::Enter => self.open_viewer(),
            Input::Char('a') => self.open_form(FormKind::Add),
            Input::Char('n') => self.open_form(FormKind::New),
            Input::Char('o') => self.open_form(FormKind::Adopt),
            Input::Char('u') => self.perform_update(false),
            Input::Char('U') => self.confirm(
                "Update every vendored asset in scope to its branch head?",
                ConfirmAction::UpdateAll,
            ),
            Input::Char('s') => self.perform_sync(false),
            Input::Char('S') => self.confirm(
                "Sync every vendored asset in scope at its pinned revision?",
                ConfirmAction::SyncAll,
            ),
            Input::Char('i') => self.perform_install(false),
            Input::Char('I') => self.confirm(
                "Install every registered asset in scope into its linkfarm?",
                ConfirmAction::InstallAll,
            ),
            Input::Char('x') => self.perform_uninstall_selected(),
            Input::Char('v') => self.open_upstreams(),
            Input::Char('d') => self.confirm_remove(),
            Input::Char('e') => self.edit_selected(),
            _ => {}
        }
    }

    fn handle_filter(&mut self, input: Input) {
        if input == Input::Esc {
            self.filter.clear();
            self.filter_text.clear();
            self.filter.set_focused(false);
            self.mode = Mode::Normal;
            return;
        }
        match self.filter.input(input) {
            TextFieldAction::Submit(text) => {
                self.filter_text = text;
                self.filter.set_focused(false);
                self.mode = Mode::Normal;
                self.clamp_selection();
            }
            TextFieldAction::Edited | TextFieldAction::Ignored => {
                self.filter_text = self.filter.content();
                self.clamp_selection();
            }
        }
    }

    fn handle_upstreams(&mut self, input: Input) {
        match input {
            Input::Esc | Input::Char('q') | Input::Char('v') => self.mode = Mode::Normal,
            Input::Char('j') | Input::Down => self.move_upstream_selection(1),
            Input::Char('k') | Input::Up => self.move_upstream_selection(-1),
            Input::Char('g') | Input::Home => self.upstream_selected = 0,
            Input::Char('G') | Input::End => {
                self.upstream_selected = self.upstreams.len().saturating_sub(1);
            }
            Input::Enter | Input::Char('x') => self.confirm_unlink_upstream(),
            Input::Char('r') => self.open_upstreams(),
            _ => {}
        }
    }

    fn handle_viewer(&mut self, input: Input) {
        if matches!(input, Input::Esc | Input::Char('q')) {
            self.viewer = None;
            self.mode = Mode::Normal;
            return;
        }
        let Some(viewer) = &mut self.viewer else {
            self.mode = Mode::Normal;
            return;
        };
        match input {
            Input::Char('j') | Input::Down => viewer.scroll_by(1),
            Input::Char('k') | Input::Up => viewer.scroll_by(-1),
            Input::PageDown => viewer.page_by(1),
            Input::PageUp => viewer.page_by(-1),
            Input::Char('g') | Input::Home => viewer.to_top(),
            Input::Char('G') | Input::End => viewer.to_bottom(),
            _ => {}
        }
    }

    fn open_upstreams(&mut self) {
        let groups = match self.ctx.load() {
            Ok(registry) => match ops::upstreams(&self.ctx, &registry) {
                Ok(groups) => groups,
                Err(e) => {
                    self.error(e.to_string());
                    return;
                }
            },
            Err(e) => {
                self.error(e.to_string());
                return;
            }
        };
        self.upstreams = groups;
        if self.upstream_selected >= self.upstreams.len() {
            self.upstream_selected = self.upstreams.len().saturating_sub(1);
        }
        self.mode = Mode::Upstreams;
    }

    fn move_upstream_selection(&mut self, delta: isize) {
        if self.upstreams.is_empty() {
            self.upstream_selected = 0;
            return;
        }
        let next = self.upstream_selected as isize + delta;
        self.upstream_selected = next.clamp(0, self.upstreams.len() as isize - 1) as usize;
    }

    fn confirm_unlink_upstream(&mut self) {
        let Some(group) = self.upstreams.get(self.upstream_selected) else {
            self.notice.show(NoticeLevel::Warn, "no upstream selected");
            return;
        };
        let count = group.asset_count();
        if count == 0 {
            self.notice.show(
                NoticeLevel::Warn,
                format!("{} has no resolved assets to unlink", group.repo),
            );
            return;
        }
        self.confirm(
            format!(
                "Unlink {count} asset(s) from {}? Files and registry entries stay.",
                group.repo
            ),
            ConfirmAction::UnlinkUpstream(group.repo.clone()),
        );
    }

    fn handle_form(&mut self, input: Input) {
        if input == Input::Esc {
            self.form = None;
            self.mode = Mode::Normal;
            return;
        }
        let Some(form) = &mut self.form else {
            self.mode = Mode::Normal;
            return;
        };

        match input {
            Input::Tab => {
                form.active = (form.active + 1) % form.fields.len();
            }
            Input::Enter => {
                let submission = match form.submission() {
                    Ok(submission) => submission,
                    Err(message) => {
                        self.notice.show(NoticeLevel::Warn, message);
                        return;
                    }
                };
                self.form = None;
                self.mode = Mode::Normal;
                self.submit(submission);
            }
            Input::Backspace => {
                form.fields[form.active].value.pop();
            }
            Input::Delete => {
                form.fields[form.active].value.clear();
            }
            Input::Char(' ') if form.fields[form.active].is_toggle() => {
                form.fields[form.active].toggle();
            }
            Input::Char('y') | Input::Char('Y') if form.fields[form.active].is_toggle() => {
                form.fields[form.active].value = "y".to_string();
            }
            Input::Char('n') | Input::Char('N') if form.fields[form.active].is_toggle() => {
                form.fields[form.active].value = "n".to_string();
            }
            Input::Char(c) if !form.fields[form.active].is_toggle() => {
                form.fields[form.active].value.push(c);
            }
            _ => {}
        }
    }

    fn handle_confirm(&mut self, input: Input) {
        match input {
            Input::Char('y') | Input::Char('Y') | Input::Enter => {
                let Some(confirm) = self.confirm.take() else {
                    self.mode = Mode::Normal;
                    return;
                };
                self.mode = confirm.return_mode;
                let reopen_upstreams = matches!(confirm.action, ConfirmAction::UnlinkUpstream(_));
                match confirm.action {
                    ConfirmAction::Wizard(prompt) => self.answer_wizard(prompt, true),
                    action => self.run_confirm(action),
                }
                if reopen_upstreams && self.registry.is_some() {
                    self.open_upstreams();
                }
            }
            Input::Char('n') | Input::Char('N') => {
                let Some(confirm) = self.confirm.take() else {
                    self.mode = Mode::Normal;
                    return;
                };
                self.mode = confirm.return_mode;
                if let ConfirmAction::Wizard(prompt) = confirm.action {
                    self.answer_wizard(prompt, false);
                }
            }
            Input::Esc => {
                let Some(confirm) = self.confirm.take() else {
                    self.mode = Mode::Normal;
                    return;
                };
                self.mode = confirm.return_mode;
                if let ConfirmAction::Wizard(prompt) = confirm.action {
                    self.wizard_deferred.insert(prompt.id);
                }
            }
            _ => {}
        }
    }

    fn open_form(&mut self, kind: FormKind) {
        self.form = Some(Form::new(kind));
        self.mode = Mode::Form;
    }

    fn confirm(&mut self, prompt: impl Into<String>, action: ConfirmAction) {
        self.confirm = Some(Confirm {
            prompt: prompt.into(),
            action,
            return_mode: self.mode,
        });
        self.mode = Mode::Confirm;
    }

    fn confirm_remove(&mut self) {
        let Some(status) = self.selected_status() else {
            self.notice.show(NoticeLevel::Warn, "no asset selected");
            return;
        };
        self.confirm(
            format!("Remove '{}'?", status.label()),
            ConfirmAction::Remove {
                kind: status.kind,
                id: status.id.clone(),
            },
        );
    }

    fn submit(&mut self, submission: Submission) {
        match submission {
            Submission::Add {
                repo,
                path,
                kinds,
                as_id,
                branch,
                rev,
                link,
            } => self.begin_add(repo, path, kinds, as_id, branch, rev, link),
            Submission::New {
                kind,
                id,
                description,
            } => {
                let result = (|| -> agency_manager_core::Result<String> {
                    let mut registry = self.ctx.load()?;
                    ops::new_asset(&self.ctx, &mut registry, kind, &id, &description, false)?;
                    Ok(format!("created authored {kind} {id}"))
                })();
                self.finish_local(result);
            }
            Submission::Adopt { kind, id, from } => {
                let result = (|| -> agency_manager_core::Result<String> {
                    let mut registry = self.ctx.load()?;
                    ops::adopt(&self.ctx, &mut registry, &id, kind, from.as_deref(), false)?;
                    Ok(format!("adopted {id}"))
                })();
                self.finish_local(result);
            }
        }
    }

    /// Declare the repository synchronously, then resolve it off the UI thread.
    #[allow(clippy::too_many_arguments)]
    fn begin_add(
        &mut self,
        repo: String,
        path: String,
        kinds: Vec<Kind>,
        as_id: Option<String>,
        branch: Option<String>,
        rev: Option<String>,
        link: bool,
    ) {
        let mut registry = match self.ctx.load() {
            Ok(registry) => registry,
            Err(e) => {
                self.error(e.to_string());
                return;
            }
        };
        let no_install = !link;
        let opts = ops::AddOptions {
            repo,
            path,
            kinds: kinds.clone(),
            as_id: as_id.clone(),
            branch,
            rev,
            no_fetch: false,
            no_install,
        };
        let entry = match ops::declare_repo(&self.ctx, &opts, &mut registry) {
            Ok(entry) => entry,
            Err(e) => {
                self.error(e.to_string());
                return;
            }
        };

        let label = entry.repo().unwrap_or(&entry.id).to_string();
        let id = entry.id.clone();
        let resolve_kinds = if kinds.is_empty() {
            Kind::ALL.to_vec()
        } else {
            kinds
        };
        self.notice
            .show(NoticeLevel::Info, format!("fetching {label}…"));
        self.reload();
        self.spawn_action_urgent(format!("fetching {label}"), true, move |ctx| {
            let mut registry = match ctx.load() {
                Ok(registry) => registry,
                Err(e) => return (NoticeLevel::Error, e.to_string(), false),
            };
            let report = ops::resolve_repo(
                ctx,
                &mut registry,
                &id,
                &resolve_kinds,
                as_id.as_deref(),
                true,
                no_install,
            );
            if report.error.is_some() {
                (NoticeLevel::Warn, report.summary(), false)
            } else {
                (NoticeLevel::Info, report.summary(), true)
            }
        });
    }

    /// Retry an unresolved repository entry, e.g. after a network failure.
    fn retry_repo(&mut self, kind: Kind, id: String, label: String) {
        self.notice
            .show(NoticeLevel::Info, format!("fetching {label}…"));
        self.spawn_action_urgent(format!("fetching {label}"), true, move |ctx| {
            let mut registry = match ctx.load() {
                Ok(registry) => registry,
                Err(e) => return (NoticeLevel::Error, e.to_string(), false),
            };
            let report = ops::resolve_repo(ctx, &mut registry, &id, &[kind], None, true, false);
            if report.error.is_some() {
                (NoticeLevel::Warn, report.summary(), false)
            } else {
                (NoticeLevel::Info, report.summary(), true)
            }
        });
    }

    fn run_confirm(&mut self, action: ConfirmAction) {
        match action {
            ConfirmAction::UpdateAll => {
                self.perform_update(true);
                return;
            }
            ConfirmAction::SyncAll => {
                self.perform_sync(true);
                return;
            }
            _ => {}
        }

        let scope = self.scope();
        let result = (|| -> agency_manager_core::Result<String> {
            let mut registry = self.ctx.load()?;
            match action {
                ConfirmAction::Remove { kind, id } => {
                    ops::remove(
                        &self.ctx,
                        &mut registry,
                        std::slice::from_ref(&id),
                        &[kind],
                        RemoveOptions {
                            keep_files: false,
                            delete_files: false,
                            no_uninstall: false,
                        },
                    )?;
                    Ok(format!("removed {kind}/{id}"))
                }
                ConfirmAction::InstallAll => {
                    let report =
                        ops::install_assets(&self.ctx, &registry, &[], &scope, false, true)?;
                    Ok(format!(
                        "linked {}, already {}, pruned {}",
                        report.linked.len(),
                        report.already.len(),
                        report.pruned.len()
                    ))
                }
                ConfirmAction::Uninstall { kind, id } => {
                    let report = ops::uninstall_assets(
                        &self.ctx,
                        &registry,
                        std::slice::from_ref(&id),
                        &[kind],
                        false,
                        false,
                    )?;
                    Ok(format!("unlinked {}", report.removed.len()))
                }
                ConfirmAction::UnlinkUpstream(repo) => {
                    let report = ops::unlink_upstream(&self.ctx, &registry, &repo, false)?;
                    Ok(format!(
                        "unlinked {} asset(s) from {}",
                        report.install.removed.len(),
                        report.matched.join(", ")
                    ))
                }
                ConfirmAction::UpdateAll | ConfirmAction::SyncAll | ConfirmAction::Wizard(_) => {
                    unreachable!()
                }
            }
        })();

        self.finish_local(result);
    }

    fn perform_update(&mut self, all: bool) {
        if !all
            && let Some(status) = self.selected_status()
            && status.is_repo()
        {
            let label = status
                .repo_target()
                .map(|(repo, _)| repo.to_string())
                .unwrap_or_else(|| status.label());
            let kind = status.kind;
            let id = status.id.clone();
            self.retry_repo(kind, id, label);
            return;
        }
        let (names, scope) = if all {
            (Vec::new(), self.scope())
        } else {
            match (self.selected_status(), self.selected_scope()) {
                (Some(status), Some(kinds)) => (vec![status.id.clone()], kinds),
                _ => {
                    self.notice.show(NoticeLevel::Warn, "no asset selected");
                    return;
                }
            }
        };
        let label = if all {
            "updating all assets".to_string()
        } else {
            "updating asset".to_string()
        };
        self.spawn_action(label, true, move |ctx| {
            let mut registry = match ctx.load() {
                Ok(registry) => registry,
                Err(e) => return (NoticeLevel::Error, e.to_string(), false),
            };
            match ops::update(
                ctx,
                &mut registry,
                &names,
                &scope,
                ops::UpdateOptions {
                    to: None,
                    branch: None,
                    no_fetch: false,
                    dry_run: false,
                    no_install: false,
                },
            ) {
                Ok(outcomes) => (
                    NoticeLevel::Info,
                    format!("updated {} asset(s)", outcomes.len()),
                    true,
                ),
                Err(e) => (NoticeLevel::Error, e.to_string(), false),
            }
        });
    }

    fn perform_sync(&mut self, all: bool) {
        if !all
            && let Some(status) = self.selected_status()
            && status.is_repo()
        {
            let label = status
                .repo_target()
                .map(|(repo, _)| repo.to_string())
                .unwrap_or_else(|| status.label());
            let kind = status.kind;
            let id = status.id.clone();
            self.retry_repo(kind, id, label);
            return;
        }
        let (names, scope) = if all {
            (Vec::new(), self.scope())
        } else {
            match (self.selected_status(), self.selected_scope()) {
                (Some(status), Some(kinds)) => (vec![status.id.clone()], kinds),
                _ => {
                    self.notice.show(NoticeLevel::Warn, "no asset selected");
                    return;
                }
            }
        };
        let label = if all {
            "syncing all assets".to_string()
        } else {
            "syncing asset".to_string()
        };
        self.spawn_action(label, true, move |ctx| {
            let mut registry = match ctx.load() {
                Ok(registry) => registry,
                Err(e) => return (NoticeLevel::Error, e.to_string(), false),
            };
            match ops::sync(ctx, &mut registry, &names, &scope, false, false) {
                Ok(outcomes) => (
                    NoticeLevel::Info,
                    format!(
                        "synced {} asset(s)",
                        outcomes
                            .iter()
                            .filter(
                                |o| o.state != agency_manager_core::vendor::VendoredState::Current
                            )
                            .count()
                    ),
                    true,
                ),
                Err(e) => (NoticeLevel::Error, e.to_string(), false),
            }
        });
    }

    fn perform_install(&mut self, all: bool) {
        let (names, scope) = if all {
            (Vec::new(), self.scope())
        } else {
            match (self.selected_status(), self.selected_scope()) {
                (Some(status), Some(kinds)) => (vec![status.id.clone()], kinds),
                _ => {
                    self.notice.show(NoticeLevel::Warn, "no asset selected");
                    return;
                }
            }
        };
        // Only a full install may prune: a single install must leave every
        // other managed link untouched.
        let result = (|| -> agency_manager_core::Result<String> {
            let registry = self.ctx.load()?;
            let report = ops::install_assets(&self.ctx, &registry, &names, &scope, false, all)?;
            if report.conflicts.is_empty() {
                Ok(format!("linked {}", report.linked.len()))
            } else {
                Ok(format!("{} conflict(s)", report.conflicts.len()))
            }
        })();
        self.finish_local(result);
    }

    fn perform_uninstall_selected(&mut self) {
        let (Some(status), Some(scope)) = (self.selected_status(), self.selected_scope()) else {
            self.notice.show(NoticeLevel::Warn, "no asset selected");
            return;
        };
        let id = status.id.clone();
        let result = (|| -> agency_manager_core::Result<String> {
            let registry = self.ctx.load()?;
            let report = ops::uninstall_assets(
                &self.ctx,
                &registry,
                std::slice::from_ref(&id),
                &scope,
                false,
                false,
            )?;
            Ok(format!("unlinked {}", report.removed.len()))
        })();
        self.finish_local(result);
    }

    fn finish_local(&mut self, result: agency_manager_core::Result<String>) {
        match result {
            Ok(message) => {
                self.notice.show(NoticeLevel::Info, message);
                self.reload();
                self.refresh_quietly();
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    fn perform_init(&mut self) {
        match ops::init(&self.ctx, false) {
            Ok(_) => {
                self.notice
                    .show(NoticeLevel::Info, "managed directory initialized");
                self.reload();
                self.refresh_quietly();
                self.maybe_ask_wizard();
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Offer any optional setup questions that have not been answered yet.
    fn maybe_ask_wizard(&mut self) {
        if self.mode != Mode::Normal {
            return;
        }

        let state = match WizardState::load(&self.ctx.paths.state(), self.ctx.paths.root()) {
            Ok(state) => state,
            Err(e) => {
                self.error(format!("could not load wizard state: {e}"));
                return;
            }
        };
        let prompt = self.registry.as_ref().and_then(|registry| {
            crate::wizard::next_prompt(&state, registry, &self.wizard_deferred)
        });
        if let Some(prompt) = prompt {
            self.confirm(prompt.question, ConfirmAction::Wizard(prompt));
        }
    }

    /// Remember a wizard answer and, when accepted, run its action.
    fn answer_wizard(&mut self, prompt: WizardPrompt, accepted: bool) {
        let result = (|| -> agency_manager_core::Result<()> {
            let mut state = WizardState::load(&self.ctx.paths.state(), self.ctx.paths.root())?;
            state.record(prompt.spec(), Answer::Bool(accepted))?;
            Ok(())
        })();

        if let Err(e) = result {
            self.error(format!("could not save wizard state: {e}"));
            return;
        }

        if accepted && prompt.action == WizardAction::ManageSkills {
            self.perform_install_self_skill();
        }
        self.maybe_ask_wizard();
    }

    /// Vendor agency-manager's own skill so agents know to create new skills here.
    fn perform_install_self_skill(&mut self) {
        self.spawn_action_urgent(
            format!("installing {}", ops::SELF_SKILL_NAME),
            true,
            |ctx| {
                let mut registry = match ctx.load() {
                    Ok(registry) => registry,
                    Err(e) => return (NoticeLevel::Error, e.to_string(), false),
                };
                match ops::add_self_skill(ctx, &mut registry) {
                    Ok(report) if report.error.is_some() => {
                        (NoticeLevel::Warn, report.summary(), false)
                    }
                    Ok(report) => (NoticeLevel::Info, report.summary(), true),
                    Err(e) => (NoticeLevel::Error, e.to_string(), false),
                }
            },
        );
    }

    fn edit_selected(&mut self) {
        let Some(status) = self.selected_status() else {
            self.notice.show(NoticeLevel::Warn, "no asset selected");
            return;
        };
        let Some(registry) = &self.registry else {
            return;
        };
        match ops::asset_file(&self.ctx, registry, &status.id, &[status.kind]) {
            Ok(path) => self.pending_edit = Some(path),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn open_viewer(&mut self) {
        let Some(status) = self.selected_status() else {
            self.notice.show(NoticeLevel::Warn, "no asset selected");
            return;
        };
        self.viewer = Some(Viewer::open(status));
        self.mode = Mode::Viewer;
    }

    fn error(&mut self, message: String) {
        self.notice.show(NoticeLevel::Error, message);
    }

    /// Show an error from the run loop or an external command.
    pub fn notify_error(&mut self, message: impl Into<String>) {
        self.error(message.into());
    }

    pub fn take_edit(&mut self) -> Option<PathBuf> {
        self.pending_edit.take()
    }
}

/// A short label for an asset's origin.
pub fn origin_label(status: &AssetStatus) -> &'static str {
    if !status.registered {
        "unregistered"
    } else if status.is_repo() {
        if status.repo_error().is_some() {
            "faulty"
        } else if status.repo_status().is_some() {
            "empty"
        } else {
            "repo"
        }
    } else if status.is_vendored() {
        "vendored"
    } else {
        "authored"
    }
}

/// A short label for an asset's link state.
pub fn link_label(link: &LinkState) -> &'static str {
    match link {
        LinkState::Linked => "linked",
        LinkState::Unlinked => "unlinked",
        LinkState::Broken => "broken",
        LinkState::ForeignDir => "foreign directory",
        LinkState::ForeignSymlink => "foreign symlink",
    }
}

impl Form {
    fn new(kind: FormKind) -> Self {
        match kind {
            FormKind::Add => Self {
                title: "Vendor assets or a repository",
                kind,
                fields: vec![
                    Field::text("repo", "owner/repo or git URL"),
                    Field::text("path", "auto: every asset"),
                    Field::text("kind", "all, skill, agent or plugin"),
                    Field::text("as", "id for a single asset"),
                    Field::text("branch", "remote HEAD"),
                    Field::text("rev", "branch head"),
                    Field::switch("link", "link into the linkfarms", false),
                ],
                active: 0,
                hint: "Tab next · link starts off (vendor only; no link) · Space toggles · Enter vendor · Esc cancel",
            },
            FormKind::New => Self {
                title: "New authored asset",
                kind,
                fields: vec![
                    Field::text("kind", "skill, agent or plugin"),
                    Field::text("id", "lowercase-hyphenated"),
                    Field::text("description", "what and when"),
                ],
                active: 0,
                hint: "Tab next · Enter create · Esc cancel",
            },
            FormKind::Adopt => Self {
                title: "Adopt an existing asset",
                kind,
                fields: vec![
                    Field::text("kind", "auto, skill, agent or plugin"),
                    Field::text("id", "asset id"),
                    Field::text("from", "path in a linkfarm"),
                ],
                active: 0,
                hint: "Tab next · Enter adopt · Esc cancel",
            },
        }
    }

    fn submission(&self) -> std::result::Result<Submission, String> {
        let value = |index: usize| self.fields[index].value.trim().to_string();
        match self.kind {
            FormKind::Add => {
                let repo = value(0);
                if repo.is_empty() {
                    return Err("repo is required".to_string());
                }
                let path = {
                    let path = value(1);
                    if path.is_empty() {
                        ".".to_string()
                    } else {
                        path
                    }
                };
                let kinds = parse_kinds(&value(2))?;
                let as_id = non_empty(value(3));
                let branch = non_empty(value(4));
                let rev = non_empty(value(5));
                let link = match value(6).to_ascii_lowercase().as_str() {
                    "" | "n" | "no" | "false" | "0" => false,
                    "y" | "yes" | "true" | "1" => true,
                    other => {
                        return Err(format!("link must be y or n, not '{other}'"));
                    }
                };
                Ok(Submission::Add {
                    repo,
                    path,
                    kinds,
                    as_id,
                    branch,
                    rev,
                    link,
                })
            }
            FormKind::New => {
                let kind = parse_kind(&value(0))?.unwrap_or(Kind::Skill);
                let id = value(1);
                if id.is_empty() {
                    return Err("id is required".to_string());
                }
                Ok(Submission::New {
                    kind,
                    id,
                    description: value(2),
                })
            }
            FormKind::Adopt => {
                let kind = parse_kind(&value(0))?;
                let id = value(1);
                if id.is_empty() {
                    return Err("id is required".to_string());
                }
                let from = non_empty(value(2)).map(PathBuf::from);
                Ok(Submission::Adopt { kind, id, from })
            }
        }
    }
}

fn parse_kind(value: &str) -> std::result::Result<Option<Kind>, String> {
    let value = value.trim();
    if value.is_empty() || value.eq_ignore_ascii_case("all") || value == "*" {
        return Ok(None);
    }
    Kind::parse(value)
        .map(Some)
        .map_err(|_| format!("kind must be all, skill, agent or plugin, not '{value}'"))
}

fn parse_kinds(value: &str) -> std::result::Result<Vec<Kind>, String> {
    if value.is_empty() || value.eq_ignore_ascii_case("all") || value == "*" {
        return Ok(Vec::new());
    }
    value
        .split(',')
        .map(|part| {
            parse_kind(part)?.ok_or_else(|| "kind must name a single kind here".to_string())
        })
        .collect()
}

fn non_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agency_manager_core::install::LinkState;
    use agency_manager_core::paths::Paths;

    fn zipless_paths(dir: &std::path::Path) -> Paths {
        Paths::resolve(
            Some(dir.join("root")),
            Some(dir.join("dest")),
            Some(dir.join("agents")),
            Some(dir.join("plugins")),
            Some(dir.join("cache")),
            Some(dir.join("state")),
        )
        .expect("paths")
    }

    #[test]
    fn a_stale_refresh_does_not_hide_links_installed_while_it_ran() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = zipless_paths(dir.path());
        let ctx = Context::new(paths, true);
        ops::init(&ctx, true).expect("init");
        let mut registry = ctx.load().expect("registry");
        ops::new_asset(&ctx, &mut registry, Kind::Skill, "alpha", "Alpha.", false).expect("alpha");
        ops::new_asset(&ctx, &mut registry, Kind::Skill, "beta", "Beta.", false).expect("beta");

        let mut app = App::new(ctx.clone());

        // A refresh starts while alpha is unlinked.
        ops::uninstall_assets(
            &ctx,
            &registry,
            &["alpha".to_string()],
            &[Kind::Skill],
            false,
            false,
        )
        .expect("uninstall");
        let mut stale = ops::list(&ctx, &registry, &[], &[], false, false).expect("list");
        let alpha = stale
            .iter_mut()
            .find(|status| status.id == "alpha")
            .expect("alpha");
        assert_eq!(alpha.link, LinkState::Unlinked);
        alpha.upstream = Some(Upstream::Current);

        // The user links it while the refresh is still fetching upstream.
        ops::install_assets(
            &ctx,
            &registry,
            &["alpha".to_string()],
            &[Kind::Skill],
            false,
            false,
        )
        .expect("install");

        // The late result must keep the upstream data without reverting the
        // link state the user just created.
        app.apply_refreshed(stale);

        let alpha = app
            .statuses
            .iter()
            .find(|status| status.id == "alpha")
            .expect("alpha");
        assert_eq!(alpha.link, LinkState::Linked);
        assert_eq!(alpha.upstream, Some(Upstream::Current));
    }

    #[test]
    fn tab_cycles_through_all_tabs_and_filters_the_rows() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = zipless_paths(dir.path());
        let ctx = Context::new(paths, true);
        ops::init(&ctx, true).expect("init");
        let mut registry = ctx.load().expect("registry");
        ops::new_asset(&ctx, &mut registry, Kind::Skill, "alpha", "Alpha.", false).expect("s");
        ops::new_asset(&ctx, &mut registry, Kind::Agent, "think", "Think.", false).expect("a");
        ops::new_asset(&ctx, &mut registry, Kind::Plugin, "timer", "Timer.", false).expect("p");

        let mut app = App::new(ctx);
        // Decline the wizard offer so keys reach the dashboard.
        if app.mode == Mode::Confirm {
            app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
        }
        assert_eq!(app.tab, Tab::All);
        assert_eq!(app.visible_indices().len(), 3);

        app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.tab, Tab::Skills);
        assert_eq!(app.visible_indices().len(), 1);
        assert_eq!(
            app.selected_status().map(|status| status.kind),
            Some(Kind::Skill)
        );

        app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.tab, Tab::Plugins);
        assert_eq!(
            app.selected_status().map(|status| status.kind),
            Some(Kind::Plugin)
        );

        app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.tab, Tab::Agents);
        assert_eq!(
            app.selected_status().map(|status| status.kind),
            Some(Kind::Agent)
        );

        app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.tab, Tab::All);
        assert_eq!(app.visible_indices().len(), 3);
    }

    #[test]
    fn switching_tabs_resets_the_selected_row() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = zipless_paths(dir.path());
        let ctx = Context::new(paths, true);
        ops::init(&ctx, true).expect("init");
        let mut registry = ctx.load().expect("registry");
        ops::new_asset(&ctx, &mut registry, Kind::Skill, "alpha", "Alpha.", false).expect("a");
        ops::new_asset(&ctx, &mut registry, Kind::Skill, "beta", "Beta.", false).expect("b");

        let mut app = App::new(ctx);
        if app.mode == Mode::Confirm {
            app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
        }
        app.selected = 1;
        app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.selected, 0);
    }

    #[test]
    fn the_add_form_submits_link_false_by_default() {
        let mut form = Form::new(FormKind::Add);
        form.fields[0].value = "owner/repo".to_string();

        match form.submission().expect("submission") {
            Submission::Add { link, .. } => assert!(!link, "default is vendor only"),
            other => panic!("unexpected submission: {other:?}"),
        }
        assert_eq!(form.fields[6].label, "link");
        assert!(!form.fields[6].is_on());
    }

    use ratatui::crossterm::event::{KeyCode, KeyModifiers};
}
