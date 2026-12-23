//! Rendering. Uses the terminal's default fg/bg plus one accent (cyan); NO_COLOR drops the accent
//! and relies on bold/dim/reverse only. Gauges are plain block characters, no background colours.

use crate::app::*;
use crate::engine::TrackInfo;
use crate::lineedit::LineEdit;
use crate::model::*;
use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph, Row, Table, TableState, Wrap},
    Frame,
};

struct Th {
    color: bool,
    ascii: bool,
}
impl Th {
    fn g(&self, uni: &'static str, asc: &'static str) -> &'static str {
        if self.ascii {
            asc
        } else {
            uni
        }
    }
    fn border(&self) -> ratatui::symbols::border::Set<'static> {
        if self.ascii {
            ratatui::symbols::border::Set {
                top_left: "+",
                top_right: "+",
                bottom_left: "+",
                bottom_right: "+",
                vertical_left: "|",
                vertical_right: "|",
                horizontal_top: "-",
                horizontal_bottom: "-",
            }
        } else {
            ratatui::symbols::border::ROUNDED
        }
    }
    fn block(&self, style: Style) -> Block<'static> {
        Block::bordered().border_set(self.border()).border_style(style)
    }
    fn accent(&self) -> Style {
        if self.color {
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }
    fn dim(&self) -> Style {
        Style::new().add_modifier(Modifier::DIM)
    }
    fn bold(&self) -> Style {
        Style::new().add_modifier(Modifier::BOLD)
    }
    fn sel(&self) -> Style {
        Style::new().add_modifier(Modifier::REVERSED)
    }
    fn key(&self) -> Style {
        self.accent()
    }
}

fn gauge(th: &Th, pct: f64, w: usize) -> String {
    let inner = w.saturating_sub(5).max(3);
    let n = ((pct / 100.0) * inner as f64).round() as usize;
    format!(
        "{}{} {:>3}%",
        th.g("█", "#").repeat(n.min(inner)),
        th.g("░", "-").repeat(inner - n.min(inner)),
        pct.round() as u32
    )
}

fn trunc(th: &Th, s: &str, w: usize) -> String {
    if s.chars().count() <= w {
        s.to_string()
    } else if th.ascii && w > 3 {
        let t: String = s.chars().take(w - 3).collect();
        format!("{}...", t)
    } else if w > 1 && !th.ascii {
        let t: String = s.chars().take(w - 1).collect();
        format!("{}…", t)
    } else {
        s.chars().take(w).collect()
    }
}

fn center(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let th = Th {
        color: app.color,
        ascii: app.ascii,
    };
    let area = f.area();
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(area);
    let nav_w = if area.width >= 70 {
        20
    } else if area.width >= 50 {
        16
    } else {
        12
    };
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(nav_w), Constraint::Min(10)])
        .split(rows[0]);
    draw_nav(f, app, &th, cols[0]);
    draw_main(f, app, &th, cols[1]);
    draw_status(f, app, &th, rows[1]);
    match &app.overlay {
        Overlay::Help => draw_help(f, &app.model, &th, area),
        Overlay::Browser(b) => draw_browser(f, b, &th, area),
        Overlay::Ps3(e) => draw_ps3(f, e, &th, area),
        Overlay::None => {}
    }
}

fn input_line<'a>(th: &Th, label: &'a str, e: &LineEdit, active: bool) -> Line<'a> {
    let (a, b) = e.split();
    let mut v = vec![Span::styled(label, th.dim()), Span::raw(a.to_string())];
    if active {
        let mut rest = b.chars();
        match rest.next() {
            Some(c) => {
                v.push(Span::styled(c.to_string(), th.sel()));
                v.push(Span::raw(rest.as_str().to_string()));
            }
            None => v.push(Span::styled(" ", th.sel())),
        }
    } else {
        v.push(Span::raw(b.to_string()));
    }
    Line::from(v)
}

fn draw_ps3(f: &mut Frame, e: &Ps3Edit, th: &Th, area: Rect) {
    let r = center(area, 50, 10);
    f.render_widget(Clear, r);
    let blk = th.block(th.accent()).title(" PS3 / SACD Ripper ");
    let inner = blk.inner(r);
    f.render_widget(blk, r);
    f.render_widget(
        Paragraph::new(vec![
            input_line(th, "Address  ", &e.host, e.field == 0),
            input_line(th, "Port     ", &e.port, e.field == 1),
            Line::raw(""),
            Line::styled(
                format!("Tab switches field   {}{} move cursor", th.g("←", "<"), th.g("→", ">")),
                th.dim(),
            ),
            Line::styled("Enter connect   Esc cancel", th.dim()),
            Line::styled("No password or encryption: use it only on a", th.dim()),
            Line::styled("network you trust.", th.dim()),
        ]),
        inner,
    );
}

fn draw_nav(f: &mut Frame, app: &mut App, th: &Th, area: Rect) {
    let focused = app.focus == Focus::Nav;
    let blk = th
        .block(if focused { th.accent() } else { th.dim() })
        .title(Span::styled(" DSD Toolbox ", if focused { th.accent() } else { th.bold() }));
    let inner = blk.inner(area);
    f.render_widget(blk, area);
    app.nav_rect = (area.x + area.width, inner.y, PAGES.len() as u16);
    let mut lines = vec![];
    for (i, p) in PAGES.iter().enumerate() {
        let cur = *p == app.model.page;
        let label = format!(" {} {}", i + 1, p.title());
        let label = trunc(th, &label, inner.width as usize);
        let style = if cur && focused {
            th.sel()
        } else if cur {
            th.accent()
        } else {
            Style::new()
        };
        let pad = " ".repeat((inner.width as usize).saturating_sub(label.chars().count()));
        lines.push(Line::styled(
            format!("{}{}", label, if cur && focused { pad } else { String::new() }),
            style,
        ));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_status(f: &mut Frame, app: &App, th: &Th, area: Rect) {
    let ud = th.g("↑↓", "Up/Dn");
    let hint: Vec<(&str, &str)> = match (&app.overlay, app.focus) {
        (Overlay::Browser(b), _) if b.in_input => vec![("Tab", "complete"), ("Enter", "open/add"), ("Esc", "list")],
        (Overlay::Browser(b), _) if b.purpose.multi() => vec![
            ("type", "find"),
            (ud, "move"),
            ("Space/Ins", "mark"),
            ("Ctrl+A", "all"),
            ("Enter", "add"),
            (th.g("←", "<"), "up"),
            ("/", "path"),
            ("Esc", "clear/close"),
        ],
        (Overlay::Browser(b), _) if b.purpose == Purpose::OutDir => vec![
            ("type", "find"),
            (ud, "move"),
            ("Enter", "open"),
            ("Ctrl+O", "choose"),
            (th.g("←", "<"), "up"),
            ("Esc", "clear/close"),
        ],
        (Overlay::Browser(_), _) => vec![
            ("type", "find"),
            (ud, "move"),
            ("Enter", "open/pick"),
            (th.g("←", "<"), "up"),
            ("/", "type path"),
            ("Esc", "clear/close"),
        ],
        (Overlay::Ps3(_), _) => vec![("Tab", "field"), ("Enter", "connect"), ("Esc", "cancel")],
        (Overlay::Help, _) => vec![("any key", "close")],
        (_, Focus::Nav) => vec![
            (ud, "page"),
            ("Tab/Enter", "to page"),
            ("1-5", "jump"),
            ("?", "help"),
            ("q", "quit"),
        ],
        (_, Focus::Main) => match app.model.page {
            Page::Disc => vec![
                (ud, "field"),
                ("Enter", "choose"),
                ("t", "source"),
                ("i/e", "ISO/PS3"),
                ("c", "connect"),
                ("o", "output"),
                ("f", "format"),
                ("a", "area"),
                ("Enter", "copy"),
                ("x", "cancel"),
                ("?", "help"),
            ],
            Page::Convert | Page::Upsample => vec![
                ("a", "add"),
                ("o", "output"),
                ("p", "preset"),
                ("s", "start"),
                ("c", "cancel"),
                ("r", "retry"),
                ("x", "clear"),
                ("?", "help"),
            ],
            Page::Results => vec![(ud, "select"), ("o", "open folder"), ("Tab", "nav"), ("?", "help")],
            Page::Measure => vec![
                ("v", "converter"),
                ("p", "profile"),
                ("r", "run"),
                ("x", "cancel"),
                ("Tab", "nav"),
                ("?", "help"),
            ],
        },
    };
    let mut spans = vec![];
    for (k, v) in hint {
        spans.push(Span::styled(k, th.key()));
        spans.push(Span::styled(format!(" {}  ", v), th.dim()));
    }
    let toast = app.toast.as_ref().map(|t| t.0.clone());
    let tw = toast
        .as_ref()
        .map(|t| t.chars().count() + 2)
        .unwrap_or(0)
        .min(area.width as usize / 2);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(1), Constraint::Length(tw as u16)])
        .split(area);
    f.render_widget(Paragraph::new(Line::from(spans)), cols[0]);
    if let Some(t) = toast {
        f.render_widget(
            Paragraph::new(Line::styled(format!(" {}", trunc(th, &t, tw.saturating_sub(1))), th.accent())).alignment(Alignment::Right),
            cols[1],
        );
    }
}

fn draw_main(f: &mut Frame, app: &mut App, th: &Th, area: Rect) {
    let focused = app.focus == Focus::Main;
    let page = app.model.page;
    let blk = th.block(if focused { th.accent() } else { th.dim() }).title(Span::styled(
        format!(" {} ", page.title()),
        if focused { th.accent() } else { th.bold() },
    ));
    let inner = blk.inner(area);
    f.render_widget(blk, area);
    let inner = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    };
    let parts = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(1)])
        .split(inner);
    f.render_widget(
        Paragraph::new(Line::styled(trunc(th, page.subtitle(), parts[0].width as usize), th.dim())),
        parts[0],
    );
    let body = parts[1];
    match page {
        Page::Disc => draw_disc(f, app, th, body),
        Page::Convert | Page::Upsample => draw_queue(f, app, th, body, focused),
        Page::Results => draw_results(f, app, th, body, focused),
        Page::Measure => draw_measure(f, app, th, body),
    }
}

fn btn<'a>(th: &Th, key: &'a str, label: &'a str, on: bool) -> Vec<Span<'a>> {
    if on {
        vec![Span::styled(format!("[{}]", key), th.key()), Span::raw(format!(" {}   ", label))]
    } else {
        vec![Span::styled(format!("[{}] {}   ", key, label), th.dim())]
    }
}

fn pick(th: &Th, s: &str) -> String {
    format!("{} {} {}", th.g("◂", "<"), s, th.g("▸", ">"))
}

fn draw_queue(f: &mut Frame, app: &mut App, th: &Th, area: Rect, focused: bool) {
    let page = app.model.page;
    let si = if page == Page::Convert { 0 } else { 1 };
    let q = app.model.queue(page).unwrap();
    let wide = area.width >= 84;
    let mut head = vec![Line::from(vec![
        Span::styled("Preset  ", th.dim()),
        Span::styled(pick(th, q.preset_name()), th.bold()),
        Span::styled("   (p)", th.dim()),
    ])];
    {
        let od = if app.model.out_dir.is_empty() {
            "Not chosen (default used)".to_string()
        } else {
            app.model.out_dir.clone()
        };
        head.push(Line::from(vec![
            Span::styled("Output  ", th.dim()),
            Span::raw(trunc(th, &od, (area.width as usize).saturating_sub(12))),
            Span::styled("   (o)", th.dim()),
        ]));
    }
    head.push(Line::raw(""));
    let hh = head.len() as u16;
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(hh),
            Constraint::Length(if area.width >= 84 { 2 } else { 3 }),
            Constraint::Min(2),
        ])
        .split(area);
    f.render_widget(Paragraph::new(head), rows[0]);

    if q.files.is_empty() {
        f.render_widget(
            Paragraph::new(vec![
                Line::styled("The queue is empty.", th.dim()),
                Line::from(vec![Span::raw("Press "), Span::styled("a", th.key()), Span::raw(" to add files.")]),
            ]),
            rows[2],
        );
    } else {
        let gw: u16 = if wide { 17 } else { 15 };
        let mut widths = vec![Constraint::Min(12), Constraint::Length(8)];
        let mut hdr = vec!["Name", "Size"];
        if wide {
            widths.push(Constraint::Length(23));
            hdr.push("Preset");
        }
        widths.push(Constraint::Length(gw));
        widths.push(Constraint::Length(11));
        hdr.push("Progress");
        hdr.push("State");
        let trows: Vec<Row> = q
            .files
            .iter()
            .map(|it| {
                let mut c = vec![it.name.clone(), fmt_size(it.size)];
                if wide {
                    c.push(q.preset_name().to_string());
                }
                c.push(gauge(th, it.pct, gw as usize));
                let mark = match it.state {
                    State::Done => th.g("✓ ", "+ "),
                    State::Failed => th.g("✗ ", "x "),
                    State::Cancelled => th.g("– ", "- "),
                    State::Running => th.g("▶ ", "> "),
                    State::Queued => th.g("· ", ". "),
                };
                c.push(format!("{}{}", mark, it.state.label()));
                Row::new(c)
            })
            .collect();
        let t = Table::new(trows, widths)
            .header(Row::new(hdr).style(th.accent()))
            .row_highlight_style(if focused { th.sel() } else { Style::new() })
            .column_spacing(1);
        let mut ts = TableState::default().with_selected(Some(app.sel[si].min(q.files.len() - 1)));
        f.render_stateful_widget(t, rows[2], &mut ts);
    }
    let mut sp = vec![];
    sp.extend(btn(th, "s", "Start", !q.running && q.has(State::Queued)));
    sp.extend(btn(th, "c", "Cancel", q.running));
    sp.extend(btn(th, "r", "Retry", q.has(State::Failed) || q.has(State::Cancelled)));
    sp.extend(btn(th, "x", "Remove completed", q.has(State::Done)));
    sp.extend(btn(th, "d", "Remove", !q.files.is_empty()));
    sp.extend(btn(th, "a", "Add files", true));
    if q.has(State::Failed) {
        sp.extend(btn(th, "e", "Show error", true));
    }
    f.render_widget(Paragraph::new(Line::from(sp)).wrap(Wrap { trim: true }), rows[1]);
}

fn kv<'a>(th: &Th, k: &'a str, v: Span<'a>) -> Line<'a> {
    Line::from(vec![Span::styled(format!("{:<18}", k), th.dim()), v])
}

fn draw_disc(f: &mut Frame, app: &mut App, th: &Th, area: Rect) {
    let d = &app.model.disc;
    // the focused row's label is highlighted, with a pointer, so Enter's target is visible
    let lab = |row: DiscRow, text: &'static str| -> Span<'static> {
        if d.row == row {
            Span::styled(format!("{}{}", th.g("▸", ">"), text), th.sel())
        } else {
            Span::styled(format!(" {}", text), th.dim())
        }
    };
    let tab = |on: bool, s: &'static str| {
        if on {
            Span::styled(format!(" {} ", s), th.sel())
        } else {
            Span::styled(format!(" {} ", s), th.dim())
        }
    };
    let mut head = vec![
        Line::from(vec![
            tab(!d.ps3, "ISO file"),
            Span::raw(" "),
            tab(d.ps3, "PS3 / SACD Ripper"),
            Span::styled("   (t)", th.dim()),
        ]),
        Line::raw(""),
    ];
    let w = area.width as usize;
    if !d.ps3 {
        head.push(Line::from(vec![
            lab(DiscRow::Source, "ISO     "),
            Span::raw(if d.iso.is_empty() {
                "No ISO chosen".to_string()
            } else {
                trunc(th, &d.iso, w.saturating_sub(24))
            }),
            Span::styled("   (Enter or i) browse", th.dim()),
        ]));
        head.push(Line::from(if d.connecting.is_some() {
            vec![Span::styled("Reading the disc...", th.accent())]
        } else {
            btn(th, "c", "Read again", !d.iso.is_empty())
        }));
    } else {
        head.push(Line::from(vec![
            lab(DiscRow::Source, "Address "),
            Span::raw(if d.host.is_empty() {
                "(not set)".to_string()
            } else {
                d.host.clone()
            }),
            Span::styled("  Port ", th.dim()),
            Span::raw(d.port.clone()),
            Span::styled("   (e) edit", th.dim()),
        ]));
        head.push(Line::from(if d.connecting.is_some() {
            vec![Span::styled(format!("Connecting{}", th.g("…", "...")), th.accent())]
        } else {
            let mut v = btn(th, "c", "Connect", true);
            if d.info.is_some() {
                v.push(Span::styled(format!("{} connected", th.g("●", "*")), th.accent()));
            }
            v
        }));
    }
    let visible = d.info.is_some();
    if visible && !d.lookup.is_empty() {
        head.push(Line::styled(trunc(th, &d.lookup, w.saturating_sub(2)), th.dim()));
    }
    head.push(Line::raw(""));
    let hh = head.len() as u16;
    let foot_h = if d.copy.is_some() || d.copied.is_some() || d.err.is_some() {
        4
    } else {
        3
    };
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(hh), Constraint::Min(0), Constraint::Length(foot_h)])
        .split(area);
    f.render_widget(Paragraph::new(head), rows[0]);
    if let (Some(info), true) = (&d.info, rows[1].height >= 3) {
        let blk = th.block(th.dim()).title(Span::styled(" Disc ", th.bold()));
        let inner = blk.inner(rows[1]);
        f.render_widget(blk, rows[1]);
        let shown: Vec<&TrackInfo> = info
            .tracks
            .iter()
            .filter(|t| info.area_names.len() < 2 || d.area_name() == Some("Both") || Some(t.area.as_str()) == d.area_name())
            .collect();
        let mut lines = vec![Line::styled(info.title.clone(), th.bold())];
        if !info.areas.is_empty() {
            lines.push(kv(th, "Areas", Span::raw(info.areas.clone())));
        }
        if !info.tracks.is_empty() {
            lines.push(kv(
                th,
                "Tracks",
                Span::raw(if d.area_name() == Some("Both") {
                    format!("{} in both areas", shown.len())
                } else if info.area_names.len() > 1 {
                    format!("{} in {}", shown.len(), d.area_name().unwrap_or(""))
                } else {
                    shown.len().to_string()
                }),
            ));
        }
        if !info.note.is_empty() {
            lines.push(Line::styled(info.note.clone(), th.dim()));
        }
        let avail = inner.height as usize;
        let tr_rows = avail.saturating_sub(lines.len() + 1);
        if tr_rows >= 2 && !shown.is_empty() {
            lines.push(Line::styled(
                format!("{:<3} {:<18} {:<13} {}", "#", "Title", "Area", "Length"),
                th.accent(),
            ));
            for t in shown.into_iter().take(tr_rows) {
                lines.push(Line::raw(format!(
                    "{:<3} {:<18} {:<13} {}",
                    t.no,
                    trunc(th, &t.title, 18),
                    t.area,
                    t.len
                )));
            }
        }
        f.render_widget(Paragraph::new(lines), inner);
    } else if !visible {
        let msg = match (&d.err, d.ps3) {
            (Some(e), _) => format!("Could not read the disc: {}", e),
            (None, true) => "Connect to see the disc.".to_string(),
            (None, false) => "Choose an ISO to see the disc.".to_string(),
        };
        f.render_widget(Paragraph::new(Line::styled(msg, th.dim())).wrap(Wrap { trim: true }), rows[1]);
    }
    let od = if app.model.out_dir.is_empty() {
        "default".to_string()
    } else {
        app.model.out_dir.clone()
    };
    let area_txt = match d.area_name() {
        Some(a) if d.info.as_ref().map(|i| i.area_names.len()).unwrap_or(0) > 1 => {
            format!(
                "{}Area {}  (a)   ",
                if d.row == DiscRow::Area { th.g("▸", ">") } else { "" },
                pick(th, a)
            )
        }
        _ => String::new(),
    };
    let mut foot = vec![
        Line::from(vec![
            lab(DiscRow::Output, "Output  "),
            Span::raw(trunc(th, &od, w.saturating_sub(12))),
            Span::styled("   (o)", th.dim()),
        ]),
        Line::from(
            vec![
                lab(DiscRow::Format, "Format  "),
                Span::styled(
                    pick(th, app.model.formats().get(d.fmt).map(|s| s.as_str()).unwrap_or("")),
                    th.bold(),
                ),
                Span::styled("  (f)    ", th.dim()),
            ]
            .into_iter()
            .chain(std::iter::once(Span::styled(
                area_txt,
                if d.row == DiscRow::Area { th.sel() } else { th.dim() },
            )))
            .chain(std::iter::once(if d.row == DiscRow::Copy {
                Span::styled(th.g("▸", ">").to_string(), th.sel())
            } else {
                Span::raw(" ")
            }))
            .chain(btn(th, "y", "Copy", visible && d.copy.is_none()))
            .chain(btn(th, "x", "Cancel", d.copy.is_some()))
            .collect::<Vec<_>>(),
        ),
    ];
    if let Some((_, pct)) = d.copy {
        foot.insert(0, {
            // the gauge is always shown; before the first sector is written the status line (a wait for
            // the MusicBrainz lookup, a busy service) follows it
            let gw = w.saturating_sub(12).min(50);
            let mut spans = vec![Span::styled("Copying  ", th.dim()), Span::raw(gauge(th, pct, gw))];
            if pct < 0.5 && !d.note.is_empty() {
                spans.push(Span::styled(
                    format!("  {}", trunc(th, &d.note, w.saturating_sub(gw + 12))),
                    th.dim(),
                ));
            }
            Line::from(spans)
        });
    } else if let Some(p) = &d.copied {
        foot.insert(
            0,
            Line::styled(
                format!("{} Copy finished: {}", th.g("✓", "+"), trunc(th, p, w.saturating_sub(18))),
                th.accent(),
            ),
        );
    } else if let Some(e) = &d.err {
        foot.insert(
            0,
            Line::styled(format!("{} {}", th.g("✗", "x"), trunc(th, e, w.saturating_sub(4))), th.accent()),
        );
    }
    f.render_widget(Paragraph::new(foot), rows[2]);
}

fn draw_results(f: &mut Frame, app: &mut App, th: &Th, area: Rect, focused: bool) {
    if app.model.results.is_empty() {
        f.render_widget(
            Paragraph::new(Line::styled("Nothing yet. Finished conversions show up here.", th.dim())),
            area,
        );
        return;
    }
    let rows: Vec<Row> = app
        .model
        .results
        .iter()
        .map(|r| Row::new(vec![r.name.clone(), r.preset.clone(), format!("{:.1} s", r.secs), r.dir.clone()]))
        .collect();
    let t = Table::new(
        rows,
        [
            Constraint::Min(26),
            Constraint::Length(23),
            Constraint::Length(8),
            Constraint::Min(14),
        ],
    )
    .header(Row::new(vec!["Name", "Preset", "Time", "Folder (o opens)"]).style(th.accent()))
    .row_highlight_style(if focused { th.sel() } else { Style::new() });
    let mut ts = TableState::default().with_selected(Some(app.sel[2].min(app.model.results.len() - 1)));
    f.render_stateful_widget(t, area, &mut ts);
}

fn draw_measure(f: &mut Frame, app: &mut App, th: &Th, area: Rect) {
    let m = &app.model.measure;
    let w = area.width as usize;
    let mut lines = vec![];
    if app.model.converters.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("Converters  ", th.dim()),
            Span::raw("none available"),
        ]));
        if let Some(n) = &app.model.measure_note {
            lines.push(Line::styled(n.clone(), th.accent()));
        }
    } else {
        lines.push(Line::from(
            std::iter::once(Span::styled("Converters  ", th.dim()))
                .chain(app.model.converters.iter().enumerate().map(|(i, c)| {
                    if i == m.converter {
                        Span::styled(format!("[{}] ", c), th.sel())
                    } else {
                        Span::styled(format!("[{}] ", c), th.bold())
                    }
                }))
                .chain(std::iter::once(Span::styled(" (v)", th.dim())))
                .collect::<Vec<_>>(),
        ));
    }
    lines.push(Line::raw(""));
    let radio = |on: bool, s: &str| {
        Span::styled(
            format!("({}) {}   ", if on { th.g("•", "*") } else { " " }, s),
            if on { th.bold() } else { th.dim() },
        )
    };
    let running = m.job.is_some();
    let mut prof = vec![Span::styled("Profile  ", th.dim())];
    for (i, p) in app.model.profiles.iter().enumerate() {
        prof.push(radio(m.profile == i, p));
    }
    prof.push(Span::styled("(p)   ", th.dim()));
    prof.extend(btn(th, "r", "Run", !running && !app.model.converters.is_empty()));
    prof.extend(btn(th, "x", "Cancel", running));
    lines.push(Line::from(prof));
    lines.push(Line::raw(""));
    if let (Some(p), true) = (m.pct, running) {
        lines.push(Line::raw(gauge(th, p, w.min(50))));
        lines.push(Line::styled(format!("Measuring{}", th.g("…", "...")), th.dim()));
    }
    if let Some(e) = &m.err {
        lines.push(Line::styled(format!("{} {}", th.g("✗", "x"), e), th.accent()));
    }
    if let Some(r) = &m.result {
        lines.push(Line::styled(format!("Result: {}", r.subject), th.bold()));
        lines.push(Line::raw(""));
        for (k, v) in &r.rows {
            lines.push(kv(th, k, Span::raw(v.clone())));
        }
        lines.push(kv(
            th,
            "Verdict",
            Span::styled(format!("{} {}", th.g("✓", "+"), r.verdict), th.accent()),
        ));
    }
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_help(f: &mut Frame, m: &Model, th: &Th, area: Rect) {
    let r = center(area, 78, 26);
    f.render_widget(Clear, r);
    let blk = th.block(th.accent()).title(" Keys ");
    let inner = blk.inner(r);
    f.render_widget(blk, r);
    let k = |a: &'static str, b: &'static str| Line::from(vec![Span::styled(format!("{:<14}", a), th.key()), Span::raw(b)]);
    let mut lines = vec![
        k("1-5", "go to page in nav order"),
        k("Tab", "switch between page list and page"),
        k("arrows / hjkl", "move; left / right = back to list / into page"),
        k("Esc", "close dialog, or back to the page list"),
        k("?", "this help"),
        k("q, Ctrl-C", "quit"),
        Line::raw(""),
        k("a / o / p", "queues: add files / output folder / preset"),
        k("s c r x d e", "start, cancel, retry, clear done, remove row, show error"),
        k("t i e c f a o", "disc: source, ISO, PS3, connect, format, area, output"),
        k("Enter", "disc: start the copy; x cancels"),
        k("v p r x", "Measure: converter, profile, run, cancel"),
        Line::raw(""),
        Line::styled("File browser: arrows/hjkl move, Enter opens a folder or adds a file.", th.dim()),
        Line::styled("Space marks files (A marks all, u clears), Enter adds every marked file.", th.dim()),
        Line::styled("/ types a path: arrows, Home, End, Ctrl-A/E/U/W edit; Tab completes.", th.dim()),
        Line::styled("c picks the current folder when choosing the output folder.", th.dim()),
        Line::raw(""),
    ];
    lines.push(Line::styled(
        if m.engine.is_real() {
            "Work runs on dsd-toolbox-core."
        } else {
            "Demo mode: all work is simulated with timers."
        },
        th.dim(),
    ));
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_browser(f: &mut Frame, b: &Browser, th: &Th, area: Rect) {
    let r = if area.width >= 90 && area.height >= 26 {
        center(area, area.width * 3 / 4, area.height * 3 / 4)
    } else {
        center(area, area.width, area.height.saturating_sub(1))
    };
    f.render_widget(Clear, r);
    let title = match b.purpose {
        Purpose::Files => " Add DSF / DFF files ",
        Purpose::PcmFiles => " Add DSD or PCM files ",
        Purpose::OutDir => " Choose output folder ",
        Purpose::Iso => " Choose ISO file ",
    };
    let blk = th.block(th.accent()).title(Span::styled(title, th.accent()));
    let inner = blk.inner(r);
    f.render_widget(blk, r);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);
    let cur = if b.in_input {
        input_line(th, "Path ", &b.input, true)
    } else {
        Line::from(vec![
            Span::styled("Dir  ", th.dim()),
            Span::raw(trunc(th, &b.dir.display().to_string(), (rows[0].width as usize).saturating_sub(6))),
        ])
    };
    f.render_widget(Paragraph::new(cur), rows[0]);
    f.render_widget(
        Paragraph::new(Line::styled(
            if b.in_input {
                "Tab completes, Enter opens or adds, Esc back to list".to_string()
            } else if b.query.is_empty() {
                "Type to find   / type a path".to_string()
            } else {
                format!(
                    "Find: {}{}   {} of {}   Esc clears",
                    b.query,
                    th.g("▏", "_"),
                    b.shown.len(),
                    b.entries.len()
                )
            },
            if b.query.is_empty() || b.in_input { th.dim() } else { th.accent() },
        )),
        rows[1],
    );
    let h = rows[2].height as usize;
    let top = if b.sel >= h { b.sel + 1 - h } else { 0 };
    let mut lines = vec![];
    for (i, e) in b.shown.iter().enumerate().skip(top).take(h) {
        let name = if e.is_dir { format!("{}/", e.name) } else { e.name.clone() };
        let size = if e.is_dir { String::new() } else { fmt_size(e.size) };
        let w = rows[2].width as usize;
        let mark = if !e.is_dir && b.marked.contains(&b.dir.join(&e.name)) {
            th.g("✓ ", "* ")
        } else {
            "  "
        };
        let l = format!(
            "{}{:<width$}{:>9} ",
            mark,
            trunc(th, &name, w.saturating_sub(14)),
            size,
            width = w.saturating_sub(13)
        );
        let st = if i == b.sel && !b.in_input {
            th.sel()
        } else if e.is_dir {
            th.accent()
        } else {
            Style::new()
        };
        lines.push(Line::styled(l, st));
    }
    f.render_widget(Paragraph::new(lines), rows[2]);
    let foot = match b.purpose {
        Purpose::OutDir => "Ctrl+O choose this folder   Enter open folder   Esc close".to_string(),
        Purpose::Files | Purpose::PcmFiles => format!(
            "Space/Ins mark   Ctrl+A all   Enter add   Esc close   {} marked, {} added",
            b.marked.len(),
            b.added
        ),
        _ => "Enter pick   Esc close".to_string(),
    };
    f.render_widget(Paragraph::new(Line::styled(foot, th.dim())), rows[3]);
}
