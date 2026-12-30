//! The file list's right-click menu: one panel with a search box over every command, submenus that open in place under their
//! row, and a star that keeps a command at the top. It draws the same [`Item`]s as the flyout menu, so what a menu offers is
//! decided in one place (`ctx_menu`) and every setting about it holds here too.

use std::cell::Cell;
use std::collections::HashSet;

use super::tree_search as search;
use super::*;

const MAX_RESULTS: usize = 60;
const SEP_H: f32 = 9.;

/// How far the pointer's light reaches: across a row, and above and below itself. Also how far outside the panel it still shows.
const GLOW_X: f32 = 120.;
const GLOW_Y: f32 = 46.;
/// The light at its brightest: the row's fill and its edge. Faint, so that the chosen row stays the one that stands out.
const GLOW_FILL: f32 = 0.09;
const GLOW_EDGE: f32 = 0.16;

/// How strongly a row `dy` above or below the pointer and `dx` beside it is lit, from 0 to 1.
fn glow_strength(dx: f32, dy: f32) -> f32 {
    let near = |d: f32, reach: f32| (1. - d.max(0.) / reach).max(0.);
    near(dy, GLOW_Y).powi(2) * near(dx, GLOW_X)
}

/// The light on one row or bar: brightest under the pointer and fading to both sides, with a faint edge. It is only paint, so
/// nothing is laid out again as the pointer moves.
fn glow(pointer: Point<Pixels>, accent: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let (left, right) = (f32::from(bounds.left()), f32::from(bounds.right()));
            let (x, y) = (f32::from(pointer.x), f32::from(pointer.y));
            // from the row's middle, so that the rows fade one after another
            let dy = (y - f32::from(bounds.center().y)).abs() - f32::from(bounds.size.height) / 2.;
            let strength = glow_strength((left - x).max(x - right), dy);
            if strength <= 0.01 {
                return;
            }
            let mid = x.clamp(left, right);
            let top = accent.opacity(GLOW_FILL * strength);
            // the colour `d` away from the brightest place
            let fade = |d: f32| accent.opacity(GLOW_FILL * strength * (1. - d / GLOW_X).max(0.));
            for (from, to, a, b) in [((mid - GLOW_X).max(left), mid, fade(mid - (mid - GLOW_X).max(left)), top), (mid, (mid + GLOW_X).min(right), top, fade((mid + GLOW_X).min(right) - mid))] {
                if to - from >= 1. {
                    let part = Bounds::new(point(px(from), bounds.top()), size(px(to - from), bounds.size.height));
                    window.paint_quad(fill(part, linear_gradient(90., linear_color_stop(a, 0.), linear_color_stop(b, 1.))));
                }
            }
            window.paint_quad(quad(bounds, px(6.), transparent_black(), px(1.), accent.opacity(GLOW_EDGE * strength), BorderStyle::default()));
        },
    )
    .absolute()
    .inset_0()
}

pub(super) struct TreeState {
    query: String,
    /// The submenus open in place, by row key.
    open: HashSet<String>,
    sel: Option<String>,
    /// The selection's and the folder's names, left out of a starred command's identity ("Add to \"Song.rar\"").
    names: Vec<String>,
    pins: Vec<String>,
    scroll: ScrollHandle,
    /// Where the panel's top was put: it stays there while the panel grows and shrinks, and moves up only to stay on screen.
    top: Cell<Option<f32>>,
    /// The tallest the panel has been (glass is made for its window's size, so there the window only grows).
    tallest: Cell<f32>,
    /// Where the pointer is, in the coordinates of the window that draws the panel: what its light follows.
    pointer: Cell<Option<Point<Pixels>>>,
    /// Settings > Context menu > the light that follows the pointer.
    glow: bool,
}

impl TreeState {
    pub(super) fn new(names: Vec<String>, pins: Vec<String>, glow: bool) -> Self {
        TreeState { query: String::new(), open: HashSet::new(), sel: None, names, pins, scroll: ScrollHandle::new(), top: Cell::new(None), tallest: Cell::new(0.), pointer: Cell::new(None), glow }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    None,
    /// One of a set of choices (Sort, Group): a dot, filled for the one in force.
    Radio(bool),
    Tick,
}

/// One command or submenu of the menu, as the tree has it.
#[derive(Clone)]
struct Node {
    key: String,
    /// What a star remembers: the names of the submenus leading here and its own.
    pin: String,
    crumbs: Vec<SharedString>,
    icon: MenuIcon,
    hint: Option<SharedString>,
    enabled: bool,
    mark: Mark,
    run: Option<Run>,
    side: Option<Side>,
    sub: Option<Vec<Entry>>,
    /// "Loading…" and its like: shown where it is, never found or starred.
    note: bool,
    /// The key of a submenu that the shell fills in later.
    wait: Option<&'static str>,
}

#[derive(Clone)]
enum Entry {
    Line,
    Node(Box<Node>),
}

#[derive(Clone)]
enum Row {
    Line,
    Empty,
    Node {
        node: Box<Node>,
        key: String,
        depth: usize,
        /// Shown with the submenus that lead to it (a result, or a starred command).
        full_path: bool,
        marked: Vec<usize>,
    },
}

/// The sections of the menu, top to bottom; a line stands between two that have something in them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    View,
    Open,
    Clipboard,
    CopyText,
    Change,
    Share,
    Tools,
    Organise,
    /// What other programs add, and everything this list does not name, before "Show more options".
    Programs,
    Properties,
}

/// The section of a command, by its name (in the language in force, as the menu was built with it).
fn section_of(label: &str) -> Section {
    use Section::*;
    let is = |names: &[&str]| names.contains(&label);
    if is(&[crate::t!("Sayfa düzeni"), crate::t!("Sırala"), crate::t!("Gruplandır"), crate::t!("Yenile"), crate::t!("Gizli öğeleri göster"), crate::t!("Klasörü düzenle"), crate::t!("Bu klasörün düzenini koru")]) {
        View
    } else if is(&[crate::t!("Aç"), crate::t!("Dosya konumunu aç"), crate::t!("Yeni sekmede aç"), crate::t!("Yeni sekmede arka planda aç"), crate::t!("Yeni pencerede aç"), crate::t!("Diğer panelde aç"), crate::t!("Şununla aç"), crate::t!("Adobe Bridge'de aç"), crate::t!("Yönetici olarak çalıştır"), crate::t!("Kur"), crate::t!("Onar"), crate::t!("Programı kaldır"), crate::t!("Bağla"), crate::t!("Yeni"), crate::t!("Bağlantıdan indir…")]) {
        Open
    } else if is(&[crate::t!("Kes"), crate::t!("Kopyala"), crate::t!("Yapıştır"), crate::t!("Kısayol yapıştır")]) {
        Clipboard
    } else if is(&[crate::t!("Öğe yolunu kopyala"), crate::t!("Tırnak içinde kopyala"), crate::t!("Yolu kopyala"), crate::t!("Adı kopyala"), crate::t!("Adı uzantısız kopyala")]) {
        CopyText
    } else if is(&[crate::t!("Yeniden adlandır"), crate::t!("Toplu yeniden adlandır…"), crate::t!("Çoğalt"), crate::t!("Sil"), crate::t!("Kalıcı olarak sil"), crate::t!("Kısayol oluştur"), crate::t!("Seçimle klasör oluştur"), crate::t!("Klasöre taşı"), crate::t!("Diğer panele kopyala"), crate::t!("Diğer panele taşı"), crate::t!("Son kullanılanlardan kaldır")]) {
        Change
    } else if is(&[crate::t!("Paylaş"), crate::t!("Gönder"), crate::t!("Ferry ile gönder")]) {
        Share
    } else if is(&[crate::t!("Sıkıştır"), crate::t!("Çıkar"), crate::t!("Dönüştür"), crate::t!("Sola döndür"), crate::t!("Sağa döndür"), crate::t!("Masaüstü arka planı yap"), crate::t!("Yazı tipini yükle"), crate::t!("Yazdır"), crate::t!("Kullanan programlar"), crate::t!("Disk kullanımını göster"), crate::t!("Klasörü düzleştir"), crate::t!("Terminalde aç"), crate::t!("inalterm'de aç"), crate::t!("Git deposu başlat"), crate::t!("Depoyu klonla…"), "Git", crate::t!("hyperdownload ile indir")]) {
        Tools
    } else if is(&[crate::t!("Kenar çubuğuna sabitle"), crate::t!("Sürücüler bölümüne ekle"), crate::t!("Sürücüler bölümünden kaldır"), crate::t!("Gruba ekle"), crate::t!("Aramada dizine alma"), crate::t!("Etiketler"), crate::t!("Etiketi kaldır"), crate::t!("Tüm etiketleri kaldır"), crate::t!("Seç"), crate::t!("Rafa ekle")])
        || [crate::t!("Gruptan kaldır"), crate::t!("Takma adı düzenle"), crate::t!("Takma ad ver")].iter().any(|n| label.starts_with(n))
    {
        Organise
    } else if label == crate::t!("Özellikler") {
        Properties
    } else {
        Programs
    }
}

/// The menu's rows put together by what they do. Within a section they keep the order the menu was built in, and so do the
/// lines other programs put between their own rows. "Show more options" ends its section.
fn grouped(items: &[Item]) -> Vec<Item> {
    let mut parts: BTreeMap<Section, Vec<Item>> = BTreeMap::new();
    let mut more = Vec::new();
    // a line in front of a program's row is kept with it
    let mut line = false;
    for item in items {
        let label = match item {
            Item::Separator => {
                line = true;
                continue;
            }
            Item::Action { label, .. } | Item::Sub { label, .. } => label,
            Item::Pair { left, .. } => &left.label,
        };
        if label.as_ref() == crate::t!("Diğer seçenekleri göster") {
            more.push(item.clone());
        } else {
            let section = section_of(label);
            let part = parts.entry(section).or_default();
            if line && section == Section::Programs && !part.is_empty() {
                part.push(Item::Separator);
            }
            part.push(item.clone());
        }
        line = false;
    }
    if !more.is_empty() {
        parts.entry(Section::Programs).or_default().extend(more);
    }
    let mut out = Vec::new();
    for part in parts.into_values() {
        if !out.is_empty() {
            out.push(Item::Separator);
        }
        out.extend(part);
    }
    out
}

fn is_branch_open(t: &TreeState, key: &str) -> bool {
    t.open.contains(key)
}

fn header_h() -> f32 {
    sized(if crate::settings::compact_menus() { 34. } else { 42. })
}

fn row_h() -> f32 {
    sized(if crate::settings::compact_menus() { 26. } else { 32. })
}

pub(super) fn width() -> f32 {
    sized(if crate::settings::compact_menus() { 320. } else { 360. })
}

fn rows_h(rows: &[Row]) -> f32 {
    rows.iter().map(|r| if matches!(r, Row::Line) { SEP_H } else { row_h() }).sum()
}

fn walk(out: &[Entry], f: &mut impl FnMut(&Node)) {
    for e in out {
        if let Entry::Node(n) = e {
            f(n);
            if let Some(sub) = &n.sub {
                walk(sub, f);
            }
        }
    }
}

/// The rows of the tree as it stands: every entry, and the entries of the submenus that are open.
fn browse(t: &TreeState, entries: &[Entry], depth: usize, rows: &mut Vec<Row>) {
    for e in entries {
        match e {
            Entry::Line => rows.push(Row::Line),
            Entry::Node(n) => {
                rows.push(Row::Node { node: n.clone(), key: n.key.clone(), depth, full_path: false, marked: Vec::new() });
                if let Some(sub) = n.sub.as_ref().filter(|_| is_branch_open(t, &n.key)) {
                    browse(t, sub, depth + 1, rows);
                }
            }
        }
    }
}

impl MenuView {
    /// The pointer moved, on the menu or near it. True when the panel has to be painted again.
    pub(super) fn set_pointer(&self, at: Option<Point<Pixels>>) -> bool {
        self.tree.as_ref().is_some_and(|t| t.glow && crate::settings::animations() && t.pointer.replace(at) != at)
    }

    fn entries(&self, items: &[Item], parent_key: &str, parents: &[SharedString], names: &[String]) -> Vec<Entry> {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        let mut out = Vec::new();
        // a level's choices are the rows between two lines, none with a picture, one of them ticked
        let radio: Vec<bool> = {
            let mut v = vec![false; items.len()];
            let mut from = 0;
            for end in 0..=items.len() {
                if end == items.len() || matches!(items[end], Item::Separator) {
                    let group = &items[from..end];
                    let choices = !parents.is_empty()
                        && group.iter().all(|i| matches!(i, Item::Action { icon: MenuIcon::None, .. }))
                        && group.iter().any(|i| matches!(i, Item::Action { checked: true, .. }));
                    v[from..end].fill(choices);
                    from = end + 1;
                }
            }
            v
        };
        let mut node = |label: &SharedString, icon: MenuIcon| {
            let n = seen.entry(label.to_string()).or_default();
            *n += 1;
            let key = format!("{parent_key}/{label}#{n}");
            let mut crumbs = parents.to_vec();
            crumbs.push(label.clone());
            let pin = crumbs.iter().map(|c| crate::ctx_menu::command_key(c, names).0).collect::<Vec<_>>().join("\u{1f}");
            Node { key, pin, crumbs, icon, hint: None, enabled: true, mark: Mark::None, run: None, side: None, sub: None, note: false, wait: None }
        };
        for (ix, item) in items.iter().enumerate() {
            match item {
                Item::Separator => out.push(Entry::Line),
                Item::Action { label, icon, hint, enabled, checked, run, side, .. } => {
                    let mut n = node(label, icon.clone());
                    n.hint = hint.clone();
                    n.enabled = *enabled;
                    n.mark = if radio[ix] { Mark::Radio(*checked) } else if *checked { Mark::Tick } else { Mark::None };
                    n.run = Some(run.clone());
                    n.side = side.clone().filter(|_| *enabled);
                    out.push(Entry::Node(Box::new(n)));
                }
                Item::Pair { left, right } => {
                    for h in [right, left] {
                        let mut n = node(&h.label, MenuIcon::Lucide(h.icon));
                        n.run = Some(h.run.clone());
                        out.push(Entry::Node(Box::new(n)));
                    }
                }
                Item::Sub { label, icon, hint, items, click, .. } => {
                    let mut n = node(label, icon.clone());
                    n.hint = hint.clone();
                    n.run = click.clone();
                    let loading = matches!(items, Sub::Pending { key, fallback: None }
                        if !matches!(self.pending.get(key), Some(Pending::Ready(v)) if !v.is_empty()));
                    if let Sub::Pending { key, .. } = items {
                        n.wait = Some(*key);
                    }
                    let inner = self.sub_items(item).map(|v| self.entries(&v, &n.key, &n.crumbs, names)).unwrap_or_default();
                    n.sub = Some(inner);
                    if loading {
                        for e in n.sub.iter_mut().flatten() {
                            if let Entry::Node(c) = e {
                                c.note = true;
                            }
                        }
                    }
                    out.push(Entry::Node(Box::new(n)));
                }
            }
        }
        out
    }

    /// The quick buttons as commands, so that the search finds them and a star can hold one.
    fn quick_nodes(&self, names: &[String]) -> Vec<Node> {
        self.quick
            .iter()
            .map(|q| {
                let (name, keys) = split_tip(&q.tip);
                Node {
                    key: format!("q/{name}"),
                    pin: crate::ctx_menu::command_key(&name, names).0,
                    crumbs: vec![name.into()],
                    icon: MenuIcon::Lucide(q.icon),
                    hint: keys.map(Into::into),
                    enabled: q.enabled,
                    mark: Mark::None,
                    run: Some(q.run.clone()),
                    side: None,
                    sub: None,
                    note: false,
                    wait: None,
                }
            })
            .collect()
    }

    fn rows(&self) -> Vec<Row> {
        let Some(t) = &self.tree else { return Vec::new() };
        let entries = self.entries(&grouped(&self.root), "", &[], &t.names);
        let mut all = self.quick_nodes(&t.names);
        // a variant beside its command (\"… as administrator\") is a command of its own to the search
        walk(&entries, &mut |n| {
            all.push(n.clone());
            if let Some(s) = &n.side {
                let mut v = n.clone();
                v.key = format!("{}/side", n.key);
                v.pin = format!("{}\u{1f}side", n.pin);
                *v.crumbs.last_mut().expect("a node has its name") = s.tip.clone();
                (v.icon, v.hint, v.run, v.side, v.sub, v.mark) = (MenuIcon::Lucide(s.icon), s.keys.clone(), Some(s.run.clone()), None, None, Mark::None);
                all.push(v);
            }
        });
        let mut rows = Vec::new();
        if t.query.trim().is_empty() {
            for pin in &t.pins {
                if let Some(n) = all.iter().find(|n| !n.note && n.pin == *pin) {
                    let key = format!("pin:{}", n.key);
                    let mut n = n.clone();
                    // at the top a starred submenu opens under its starred row, not under both
                    if let Some(sub) = &mut n.sub {
                        for e in sub.iter_mut() {
                            if let Entry::Node(c) = e {
                                c.key = format!("pin:{}", c.key);
                            }
                        }
                    }
                    let inner = n.sub.clone().filter(|_| t.open.contains(&key));
                    rows.push(Row::Node { node: Box::new(n), key, depth: 0, full_path: true, marked: Vec::new() });
                    if let Some(sub) = inner {
                        browse(t, &sub, 1, &mut rows);
                    }
                }
            }
            if !rows.is_empty() {
                rows.push(Row::Line);
            }
            browse(t, &entries, 0, &mut rows);
        } else {
            let mut found: Vec<(bool, u32, Node, Vec<usize>)> = all
                .into_iter()
                .filter(|n| !n.note)
                .filter_map(|n| {
                    let text = n.crumbs.iter().map(|c| c.as_ref()).collect::<Vec<_>>().join(" ");
                    let name_at = text.chars().count() - n.crumbs.last().map_or(0, |c| c.chars().count());
                    let m = search::matches(&t.query, &text, name_at)?;
                    // a submenu with nothing to run is found by its own name, not by every command under it
                    if n.sub.is_some() && n.run.is_none() && m.chars.iter().all(|&c| c < name_at) {
                        return None;
                    }
                    Some((n.enabled, m.score, n, m.chars))
                })
                .collect();
            // a stable sort: equal matches keep the menu's order
            found.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
            found.truncate(MAX_RESULTS);
            rows.extend(found.into_iter().map(|(_, _, n, marked)| Row::Node { key: n.key.clone(), node: Box::new(n), depth: 0, full_path: true, marked }));
            if rows.is_empty() {
                rows.push(Row::Empty);
            }
        }
        rows
    }

    /// The row the keyboard is on: the chosen one, or while searching the first that can be run.
    fn selected(&self, rows: &[Row]) -> Option<usize> {
        let t = self.tree.as_ref()?;
        let chosen = t.sel.as_ref().and_then(|s| rows.iter().position(|r| matches!(r, Row::Node { key, .. } if key == s)));
        chosen.or_else(|| (!t.query.trim().is_empty()).then(|| rows.iter().position(|r| matches!(r, Row::Node { node, .. } if node.enabled))).flatten())
    }

    fn quick_shown(&self) -> bool {
        !self.quick.is_empty() && self.tree.as_ref().is_some_and(|t| t.query.is_empty())
    }

    /// Everything of the panel but its list.
    fn chrome_h(&self, m: &Metrics) -> f32 {
        header_h() + 1. + if self.quick_shown() { quick_h(m) } else { 0. } + 2. * m.pad_y
    }

    /// The panel's place inside `area` for a menu opened at `anchor`.
    pub(super) fn tree_layout(&self, area: Bounds<Pixels>, anchor: Point<Pixels>) -> Vec<Bounds<Pixels>> {
        let Some(t) = &self.tree else { return Vec::new() };
        let m = liquid::metrics(self.surface.glass());
        let (ax, ay) = (f32::from(area.origin.x), f32::from(area.origin.y));
        let (right, bottom) = (ax + f32::from(area.size.width), ay + f32::from(area.size.height));
        let border = if self.bordered() && self.popup.is_some() && std::env::var_os("RF_INWINDOW_MENU").is_none() { 2. } else { 0. };
        let max_h = (bottom - ay - 2. * EDGE).min(sized(720.)).max(row_h());
        let mut h = (self.chrome_h(&m) + rows_h(&self.rows()) + border).min(max_h);
        if self.surface.glass() && self.popup.is_some() {
            h = h.max(t.tallest.get()).min(max_h);
            t.tallest.set(h);
        }
        let w = self.width();
        let (px_, py_) = (f32::from(anchor.x), f32::from(anchor.y));
        let x = if px_ + w > right - EDGE { px_ - w } else { px_ };
        let x = x.clamp(ax + EDGE, (right - EDGE - w).max(ax + EDGE));
        let y = match t.top.get() {
            Some(top) => top.min(bottom - EDGE - h).max(ay + EDGE),
            None => menu_y(ay, bottom, py_, h),
        };
        t.top.set(Some(y));
        vec![Bounds::new(point(px(x), px(y)), size(px(w), px(h)))]
    }

    fn toggle_open(&mut self, key: &str, node_sub: bool, cx: &mut Context<Self>) {
        if !node_sub {
            return;
        }
        let Some(t) = &mut self.tree else { return };
        if !t.open.remove(key) {
            t.open.insert(key.to_string());
            // a submenu still loading gets its deadline, as a flyout's does
            let mut wait = None;
            let entries = self.entries(&grouped(&self.root), "", &[], &[]);
            walk(&entries, &mut |n| {
                if n.key.trim_start_matches("pin:") == key.trim_start_matches("pin:") {
                    wait = n.wait;
                }
            });
            if let Some(w) = wait {
                self.note_pending_opened(w);
                self.wake_at_deadlines(cx);
            }
        }
        if let Some(t) = &mut self.tree {
            t.sel = Some(key.to_string());
        }
        cx.notify();
    }

    fn choose(&mut self, row: &Row, window: &mut Window, cx: &mut Context<Self>) {
        let Row::Node { node, key, .. } = row else { return };
        if !node.enabled || node.note {
            return;
        }
        if let Some(run) = node.run.clone() {
            run_in_main(run, window, cx);
        } else if self.tree.as_ref().is_some_and(|t| !t.query.is_empty()) {
            // a submenu found by the search: back to the tree, with the way to it open
            if let Some(t) = &mut self.tree {
                t.query.clear();
                let mut at = 0;
                while let Some(end) = key[at..].find('#').map(|p| at + p) {
                    let stop = key[end + 1..].find('/').map_or(key.len(), |p| end + 1 + p);
                    t.open.insert(key[..stop].to_string());
                    at = stop;
                }
                t.sel = Some(key.clone());
                cx.notify();
            }
        } else {
            self.toggle_open(&key.clone(), node.sub.is_some(), cx);
        }
    }

    fn toggle_pin(&mut self, pin: &str, cx: &mut Context<Self>) {
        let Some(t) = &mut self.tree else { return };
        if let Some(i) = t.pins.iter().position(|p| p == pin) {
            t.pins.remove(i);
        } else {
            t.pins.push(pin.to_string());
        }
        let pins = t.pins.clone();
        crate::settings::update(cx, move |s| s.menu.starred_commands = pins);
        cx.notify();
    }

    fn set_query(&mut self, q: String, cx: &mut Context<Self>) {
        if let Some(t) = &mut self.tree {
            t.query = q;
            t.sel = None;
            t.scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        }
    }

    pub(super) fn tree_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        let key = match ev.keystroke.key.as_str() {
            "left" if gpui::layout_rtl() => "right",
            "right" if gpui::layout_rtl() => "left",
            k => k,
        };
        let rows = self.rows();
        let sel = self.selected(&rows);
        let query = self.tree.as_ref().map(|t| t.query.clone()).unwrap_or_default();
        let pickable: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Node { node, .. } if node.enabled && !node.note)).map(|(i, _)| i).collect();
        let go = |me: &mut Self, ix: usize, cx: &mut Context<Self>| {
            if let (Some(t), Row::Node { key, .. }) = (&mut me.tree, &rows[ix]) {
                t.sel = Some(key.clone());
                t.scroll.scroll_to_item(ix);
                cx.notify();
            }
        };
        match key {
            "escape" if !query.is_empty() => self.set_query(String::new(), cx),
            "escape" => close(window, cx),
            "down" | "up" | "tab" | "pagedown" | "pageup" | "home" | "end" => {
                if !pickable.is_empty() {
                    let n = pickable.len() as isize;
                    let cur = sel.and_then(|s| pickable.iter().position(|&i| i == s)).map(|p| p as isize);
                    let back = key == "up" || (key == "tab" && m.shift);
                    let next = match key {
                        "home" => 0,
                        "end" => n - 1,
                        "pagedown" => (cur.unwrap_or(-1) + 8).min(n - 1),
                        "pageup" => (cur.unwrap_or(n) - 8).max(0),
                        _ if back => (cur.unwrap_or(0) - 1).rem_euclid(n),
                        _ => (cur.map_or(0, |c| c + 1)).rem_euclid(n),
                    };
                    go(self, pickable[next as usize], cx);
                }
            }
            "right" | "left" => {
                if let Some(ix) = sel
                    && let Row::Node { node, key: k, depth, .. } = &rows[ix]
                {
                    let open = self.tree.as_ref().is_some_and(|t| is_branch_open(t, k));
                    if key == "right" && node.sub.is_some() && !open && query.is_empty() {
                        self.toggle_open(k, true, cx);
                    } else if key == "right" && open && ix + 1 < rows.len() {
                        go(self, ix + 1, cx);
                    } else if key == "left" && open {
                        self.toggle_open(k, true, cx);
                    } else if key == "left" && *depth > 0 {
                        if let Some(up) = (0..ix).rev().find(|&i| matches!(&rows[i], Row::Node { depth: d, .. } if *d < *depth)) {
                            go(self, up, cx);
                        }
                    }
                }
            }
            "enter" if m.shift => {
                if let Some(ix) = sel {
                    match &rows[ix] {
                        Row::Node { node, .. } if node.side.is_some() => run_in_main(node.side.as_ref().expect("checked").run.clone(), window, cx),
                        row => self.choose(row, window, cx),
                    }
                }
            }
            "enter" => {
                if let Some(ix) = sel {
                    self.choose(&rows[ix], window, cx);
                }
            }
            "space" if query.is_empty() => {
                if let Some(ix) = sel {
                    self.choose(&rows[ix], window, cx);
                }
            }
            "backspace" => {
                let mut q = query;
                if m.control {
                    q = search::without_last_word(&q).to_string();
                } else {
                    q.pop();
                }
                self.set_query(q, cx);
            }
            "d" if m.control && !m.alt => {
                if let Some(Row::Node { node, .. }) = sel.map(|i| &rows[i]) {
                    self.toggle_pin(&node.pin, cx);
                }
            }
            "v" if m.control && !m.alt => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    let text: String = text.lines().next().unwrap_or("").chars().take(80).collect();
                    self.set_query(format!("{query}{text}"), cx);
                }
            }
            _ if m.alt && !m.control => {
                // Alt and a letter: the access key the letter alone was before there was a search box
                let found = mnemonic_candidates(key, ev.keystroke.key_char.as_deref(), false, false).into_iter().flatten().find_map(|ch| {
                    self.root
                        .iter()
                        .find(|i| i.mnemonic_char() == Some(ch))
                        .and_then(|i| match i {
                            Item::Action { run, .. } => Some(run.clone()),
                            Item::Sub { click, .. } => click.clone(),
                            _ => None,
                        })
                        .or_else(|| self.quick.iter().find(|q| q.enabled && q.key == Some(ch)).map(|q| q.run.clone()))
                });
                match found {
                    Some(run) => run_in_main(run, window, cx),
                    None => return,
                }
            }
            _ => {
                // (AltGr arrives as Ctrl+Alt and does type)
                if m.platform || (m.control && !m.alt) {
                    return;
                }
                let Some(ch) = ev.keystroke.key_char.as_deref().filter(|c| !c.is_empty() && !c.chars().any(char::is_control)) else { return };
                if query.chars().count() < 80 {
                    self.set_query(format!("{query}{ch}"), cx);
                }
            }
        }
        cx.stop_propagation();
    }

    fn render_tree_row(&self, ix: usize, row: &Row, selected: bool, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let (node, key, depth, full_path, marked) = match row {
            Row::Line => {
                return div().h(px(SEP_H)).flex_shrink_0().flex().items_center().child(div().h(px(1.)).flex_1().mx_2().bg(p.divider)).into_any_element();
            }
            Row::Empty => {
                return h_flex().h(px(row_h())).flex_shrink_0().px_3().items_center().text_sm().text_color(p.text_secondary).child(crate::t!("Eşleşen komut yok")).into_any_element();
            }
            Row::Node { node, key, depth, full_path, marked } => (node, key.clone(), *depth, *full_path, marked),
        };
        let compact = crate::settings::compact_menus();
        let usable = node.enabled && !node.note;
        let ink = if usable { p.text } else { p.text_tertiary };
        let pinned = self.tree.as_ref().is_some_and(|t| t.pins.contains(&node.pin));
        let open = self.tree.as_ref().is_some_and(|t| is_branch_open(t, &key));
        let searching = self.tree.as_ref().is_some_and(|t| !t.query.trim().is_empty());

        // the name, after the submenus that lead to it in a result or a starred row
        let mut label = h_flex().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().gap_1();
        let shown: &[SharedString] = if full_path { &node.crumbs } else { &node.crumbs[node.crumbs.len() - 1..] };
        let mut at = 0;
        for (i, crumb) in shown.iter().enumerate() {
            let len = crumb.chars().count();
            let chars: Vec<usize> = marked.iter().filter(|&&c| c >= at && c < at + len).map(|&c| c - at).collect();
            let strong = HighlightStyle { color: Some(p.accent), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
            let marks: Vec<_> = search::byte_ranges(crumb, &chars).into_iter().map(|r| (r, strong)).collect();
            let last = i + 1 == shown.len();
            if i > 0 {
                label = label.child(Icon::new(L::ChevronRight).size(px(sized(12.))).text_color(p.text_tertiary));
            }
            label = label.child(
                div()
                    .overflow_hidden()
                    .text_ellipsis()
                    .map(|d| if last { d.flex_shrink_0().max_w(px(sized(200.))) } else { d.min_w(px(sized(24.))).text_color(p.text_secondary) })
                    .child(StyledText::new(crumb.clone()).with_highlights(marks)),
            );
            at += len + 1;
        }

        let pin = node.pin.clone();
        let star = (!node.note && (selected || pinned)).then(|| {
            div()
                .id(("tree-star", ix))
                .size(px(sized(22.)))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|d| d.bg(p.press_fill()))
                .child(Icon::new(L::Star).size(px(sized(14.))).text_color(if pinned { p.accent } else { p.text_tertiary }))
                .tooltip(move |_, cx| menu_tooltip(format!("{}  (Ctrl+D)", if pinned { crate::t!("Yıldızı kaldır") } else { crate::t!("Yıldızla") }).into(), cx))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |m, _, _, cx| {
                    cx.stop_propagation();
                    m.toggle_pin(&pin, cx);
                }))
        });
        let mark: Option<AnyElement> = match node.mark {
            Mark::None => None,
            Mark::Tick => Some(Icon::new(L::Check).size(px(sized(14.))).text_color(p.accent).into_any_element()),
            Mark::Radio(on) => Some(
                div()
                    .size(px(sized(14.)))
                    .flex_shrink_0()
                    .rounded_full()
                    .border_1()
                    .border_color(if on { p.accent } else { p.text_tertiary })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(on, |d| d.child(div().size(px(sized(6.))).rounded_full().bg(p.accent)))
                    .into_any_element(),
            ),
        };
        // the chevron opens the submenu also where a click on the row runs something ("Compress")
        let chevron = (node.sub.is_some() && !(searching && node.run.is_some())).then(|| {
            let key = key.clone();
            div()
                .id(("tree-chevron", ix))
                .size(px(sized(22.)))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .hover(|d| d.bg(p.press_fill()))
                .child(Icon::new(if open { L::ChevronDown } else { L::ChevronRight }).size(px(sized(13.))).text_color(p.text_secondary))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |m, _, window, cx| {
                    cx.stop_propagation();
                    if searching {
                        let rows = m.rows();
                        if let Some(row) = rows.get(ix).cloned() {
                            m.choose(&row, window, cx);
                        }
                    } else {
                        m.toggle_open(&key, true, cx);
                    }
                }))
        });
        let side = node.side.as_ref().map(|s| side_button(0, ix, s, p, cx));
        let light = self.tree.as_ref().and_then(|t| t.pointer.get()).filter(|_| usable).map(|at| glow(at, p.accent));
        let hover_key = key.clone();
        let chosen = row.clone();

        // one line down the left of an open submenu's rows, so it shows where they belong and where they end
        let guides = (0..depth).map(|_| div().w(px(sized(20.))).h(px(row_h())).flex_shrink_0().flex().justify_center().child(div().w(px(1.)).h(px(row_h())).bg(p.text_tertiary.opacity(0.35))));

        h_flex()
            .id(("tree-row", ix))
            .relative()
            .h(px(row_h()))
            .flex_shrink_0()
            .pl_2()
            .pr_1()
            .items_center()
            .rounded(px(6.))
            .map(|d| if compact { d.text_size(compact_text()) } else { d.text_sm() })
            .text_color(ink)
            .when(selected && usable, |d| d.bg(p.accent.opacity(0.22)))
            .children(light)
            .children(guides)
            .child(div().w(icon_size()).mr_2().flex_shrink_0().flex().items_center().justify_center().child(icon_element(&node.icon, node.enabled, p, self.windows_icons, self.original_icons, cx)))
            .child(label)
            .children(star)
            .children(side)
            .children(node.hint.clone().map(|h| div().ml_2().flex_shrink_0().text_xs().text_color(p.text_secondary).child(h)))
            .children(mark.map(|m| div().ml_2().flex_shrink_0().child(m)))
            .child(div().w(px(sized(24.))).ml_1().flex_shrink_0().children(chevron))
            .on_mouse_move(cx.listener(move |m, _, _, cx| {
                if let Some(t) = &mut m.tree
                    && t.sel.as_ref() != Some(&hover_key)
                {
                    t.sel = Some(hover_key.clone());
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |m, _, window, cx| m.choose(&chosen, window, cx)))
            .into_any_element()
    }

    /// The whole panel: the search box, the quick buttons and the list.
    pub(super) fn render_tree(&self, p: &Palette, max_h: Option<f32>, cx: &mut Context<Self>) -> AnyElement {
        let Some(t) = &self.tree else { return div().into_any_element() };
        let m = liquid::metrics(self.surface.glass());
        let rows = self.rows();
        let sel = self.selected(&rows);
        let border = if self.bordered() && self.popup.is_some() && std::env::var_os("RF_INWINDOW_MENU").is_none() { 2. } else { 0. };
        let list_h = rows_h(&rows);
        let room = max_h.map_or(list_h, |h| (h - border - self.chrome_h(&m)).max(row_h()));
        let scroll = list_h > room + FIT_SLACK;

        let caret = div().w(px(1.)).h(px(sized(16.))).flex_shrink_0().bg(p.accent);
        let header = h_flex()
            .h(px(header_h()))
            .flex_shrink_0()
            .pl_3()
            .pr_1()
            .gap_2()
            .items_center()
            .text_sm()
            .child(Icon::new(L::Search).size(px(sized(15.))).text_color(p.text_secondary))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .items_center()
                    .when(t.query.is_empty(), |d| d.child(caret).child(div().pl_1().text_color(p.text_tertiary).child(crate::t!("Komutlarda ara"))))
                    .when(!t.query.is_empty(), |d| {
                        d.child(t.query.clone()).child(div().w(px(1.)).h(px(sized(16.))).flex_shrink_0().bg(p.accent))
                    }),
            )
            .child(
                div()
                    .id("tree-close")
                    .size(px(sized(26.)))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .hover(|d| d.bg(p.menu_hover_fill()))
                    .child(Icon::new(L::X).size(px(sized(14.))).text_color(p.text_secondary))
                    .on_click(cx.listener(|m, _, window, cx| {
                        if m.tree.as_ref().is_some_and(|t| !t.query.is_empty()) {
                            m.set_query(String::new(), cx);
                        } else {
                            close(window, cx);
                        }
                    })),
            );

        let mut list = v_flex().id("tree-list").relative().when(scroll, |d| d.max_h(px(room)).overflow_y_scroll().track_scroll(&t.scroll));
        for (ix, row) in rows.iter().enumerate() {
            list = list.child(self.render_tree_row(ix, row, sel == Some(ix), p, cx));
        }
        let body: AnyElement = if scroll {
            div().relative().child(list.pr(px(10.))).child(Scrollbar::vertical("tree-scrollbar", &t.scroll, ScrollbarMode::Always)).into_any_element()
        } else {
            list.into_any_element()
        };
        v_flex()
            .w_full()
            .px(px(m.pad_x))
            .py(px(m.pad_y))
            .child(header)
            .child(div().h(px(1.)).flex_shrink_0().bg(p.divider))
            .when(self.quick_shown(), |d| d.child(div().relative().children(t.pointer.get().map(|at| glow(at, p.accent))).child(self.render_quick(p, cx))))
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{GLOW_X, GLOW_Y, Item, MenuIcon, glow_strength, grouped};

    #[test]
    fn rows_are_put_into_sections() {
        let row = |label: &str| Item::action(label.to_string(), MenuIcon::None, |_, _| {});
        let items = [crate::t!("Özellikler"), crate::t!("Sil"), "7-Zip", crate::t!("Diğer seçenekleri göster"), crate::t!("Kes"), crate::t!("Aç"), "Git", crate::t!("Kopyala")].map(row);
        let shown: Vec<String> = grouped(&items)
            .iter()
            .map(|i| match i {
                Item::Action { label, .. } => label.to_string(),
                _ => "-".to_string(),
            })
            .collect();
        let want = [crate::t!("Aç"), "-", crate::t!("Kes"), crate::t!("Kopyala"), "-", crate::t!("Sil"), "-", "Git", "-", "7-Zip", crate::t!("Diğer seçenekleri göster"), "-", crate::t!("Özellikler")];
        assert_eq!(shown, want);
    }

    #[test]
    fn the_light_fades_with_distance_and_ends() {
        assert_eq!(glow_strength(0., 0.), 1.);
        assert!(glow_strength(0., 10.) > glow_strength(0., 40.));
        assert!(glow_strength(10., 0.) > glow_strength(100., 0.));
        assert_eq!(glow_strength(0., GLOW_Y), 0.);
        assert_eq!(glow_strength(GLOW_X, 0.), 0.);
    }
}
