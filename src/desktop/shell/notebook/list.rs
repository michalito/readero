//! The saved passages. A row leads to its passage; the rest is in its details.
//!
//! A passage keeps its row for as long as it is there, so that the focus and the
//! place in the list stay whatever else changes.
use super::*;
use readero::passage::Quotation;
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
};

pub(super) enum Event {
    Follow(String),
    Rename(String, String),
    /// Connect the passage to notes that are still to be selected.
    Connect(String),
    /// Take the passage off the section that the list was told of.
    Disconnect(String),
    Delete(String),
}

/// What a row says.
pub(super) struct Entry {
    id: String,
    name: String,
    source: String,
}

type LookUp = dyn Fn(&str) -> Option<SavedPassage>;
/// Where each passage belongs. The connected ones come first.
type Order = HashMap<String, (bool, usize)>;

struct Row {
    row: gtk::ListBoxRow,
    name: gtk::Label,
    source: gtk::Label,
    disconnect: gtk::Button,
    details: gtk::MenuButton,
}

/// The details that are open, with a name the reader may be changing.
struct Naming {
    id: String,
    name: gtk::Entry,
    popover: gtk::Popover,
}

pub(super) struct List {
    title: gtk::Label,
    list: gtk::ListBox,
    scroll: gtk::ScrolledWindow,
    rows: RefCell<HashMap<String, Row>>,
    order: Rc<RefCell<Order>>,
    /// The passages of the section with the caret.
    connected: RefCell<Vec<String>>,
    /// Quotations that could not be found in the document as it is now, by
    /// passage. Undo can bring one back that was replaced since.
    lost: RefCell<HashMap<String, Quotation>>,
    naming: RefCell<Option<Naming>>,
    look_up: Box<LookUp>,
    on_event: Box<dyn Fn(Event)>,
}

impl List {
    /// `look_up` tells what is known of a passage when its details are opened.
    pub(super) fn new(
        ui: &gtk::Builder,
        look_up: impl Fn(&str) -> Option<SavedPassage> + 'static,
        on_event: impl Fn(Event) + 'static,
    ) -> Rc<Self> {
        let list: gtk::ListBox = find(ui, "passages");
        let order: Rc<RefCell<Order>> = Rc::default();
        let places = Rc::clone(&order);
        list.set_sort_func(move |a, b| {
            let places = places.borrow();
            let place = |row: &gtk::ListBoxRow| places.get(row.widget_name().as_str()).copied();
            // Those that are connected come first.
            match (place(a), place(b)) {
                (Some((a, i)), Some((b, j))) => b.cmp(&a).then(i.cmp(&j)),
                _ => Ordering::Equal,
            }
            .into()
        });
        let places = Rc::clone(&order);
        list.set_header_func(move |row, before| {
            let connected = |row: &gtk::ListBoxRow| {
                let place = places.borrow().get(row.widget_name().as_str()).copied();
                place.is_some_and(|(connected, _)| connected)
            };
            // The title says which ones the first are. A line sets them apart that
            // takes no room, for the notes above would move with it.
            if before.is_some_and(connected) && !connected(row) {
                row.add_css_class("apart");
            } else {
                row.remove_css_class("apart");
            }
        });
        let list = Rc::new(Self {
            title: find(ui, "passages_title"),
            list,
            scroll: find(ui, "passages_scroll"),
            rows: RefCell::default(),
            order,
            connected: RefCell::default(),
            lost: RefCell::default(),
            naming: RefCell::default(),
            look_up: Box::new(look_up),
            on_event: Box::new(on_event),
        });
        let weak = Rc::downgrade(&list);
        list.list.connect_row_activated(move |_, row| {
            if let Some(list) = weak.upgrade() {
                (list.on_event)(Event::Follow(row.widget_name().into()));
            }
        });
        list
    }

    pub(super) fn entry(&self, saved: &SavedPassage) -> Entry {
        Entry {
            id: saved.id.clone(),
            name: saved.label.clone(),
            source: self.source(saved),
        }
    }

    /// Shows these passages. True if the row with the focus went and there is
    /// none to take it.
    pub(super) fn show(self: &Rc<Self>, entries: &[Entry]) -> bool {
        let focused = self.list.focus_child().and_downcast::<gtk::ListBoxRow>();
        let place = focused.as_ref().map(|row| row.index());
        let ids: HashSet<_> = entries.iter().map(|entry| &entry.id).collect();
        let gone: Vec<_> = self
            .rows
            .borrow_mut()
            .extract_if(|id, _| !ids.contains(id))
            .collect();
        for (_, row) in gone {
            self.list.remove(&row.row);
        }
        for entry in entries {
            let new = !self.rows.borrow().contains_key(&entry.id);
            if new {
                let row = self.row(&entry.id);
                self.rows.borrow_mut().insert(entry.id.clone(), row);
            }
            self.describe(entry);
        }
        self.arrange(entries.iter().map(|entry| entry.id.as_str()));
        self.scroll.set_visible(!entries.is_empty());
        self.show_title();
        let gone = focused.is_some_and(|row| row.parent().is_none());
        gone && !(0..=place.unwrap_or(0))
            .rev()
            .find_map(|index| self.list.row_at_index(index))
            .is_some_and(|row| row.grab_focus())
    }

    /// Puts the passages of the section with the caret first.
    pub(super) fn show_connected(&self, passages: &[String]) {
        if *self.connected.borrow() == passages {
            return;
        }
        self.connected.replace(passages.to_vec());
        let mut order: Vec<_> = self
            .order
            .borrow()
            .iter()
            .map(|(id, (_, index))| (*index, id.clone()))
            .collect();
        order.sort();
        self.arrange(order.iter().map(|(_, id)| id.as_str()));
        if !passages.is_empty() {
            self.scroll.vadjustment().set_value(0.0);
        }
        self.show_title();
    }

    fn show_title(&self) {
        self.title.set_text(if self.rows.borrow().is_empty() {
            "Select words in the document and save them to keep them here."
        } else if self.connected.borrow().is_empty() {
            "Saved passages"
        } else {
            "Passages for this section"
        });
    }

    fn arrange<'a>(&self, ids: impl Iterator<Item = &'a str>) {
        let connected = self.connected.borrow();
        let order: Order = ids
            .enumerate()
            .map(|(index, id)| (id.to_owned(), (connected.iter().any(|c| c == id), index)))
            .collect();
        for (id, row) in self.rows.borrow().iter() {
            let first = order.get(id).is_some_and(|(connected, _)| *connected);
            if !first && row.disconnect.has_focus() {
                row.row.grab_focus();
            }
            row.disconnect.set_visible(first);
        }
        if *self.order.borrow() != order {
            self.order.replace(order);
            self.list.invalidate_sort();
            self.list.invalidate_headers();
        }
    }

    /// Remembers whether the document has the words of this passage. The list
    /// is to be shown again.
    pub(super) fn set_lost(&self, saved: &SavedPassage, lost: bool) {
        let Some(quotation) = &saved.quotation else {
            return;
        };
        if lost {
            let id = saved.id.clone();
            self.lost.borrow_mut().insert(id, quotation.clone());
        } else if self.is_lost(saved) {
            self.lost.borrow_mut().remove(&saved.id);
        }
    }

    pub(super) fn is_lost(&self, saved: &SavedPassage) -> bool {
        saved.quotation.is_some() && self.lost.borrow().get(&saved.id) == saved.quotation.as_ref()
    }

    /// The document is not what it was. Its words are to be looked for again.
    pub(super) fn forget_lost(&self) {
        self.lost.take();
    }

    /// Selects a passage and brings it into view, wherever the focus is.
    pub(super) fn reveal(&self, id: &str) {
        let Some(row) = self.rows.borrow().get(id).map(|row| row.row.clone()) else {
            return;
        };
        self.list.select_row(Some(&row));
        // A new row has its place only after the next layout.
        let laid_out = Cell::new(false);
        let view = self.scroll.vadjustment();
        self.list.add_tick_callback(move |list, _| {
            if !laid_out.replace(true) {
                return glib::ControlFlow::Continue;
            }
            if let Some(bounds) = row.compute_bounds(list) {
                let top = f64::from(bounds.y());
                view.clamp_page(top, top + f64::from(bounds.height()));
            }
            glib::ControlFlow::Break
        });
    }

    /// Keeps the name that is being changed, and closes the details.
    pub(super) fn finish_naming(&self) {
        let Some(naming) = self.naming.take() else {
            return;
        };
        let name = naming.name.text();
        naming.popover.popdown();
        if !name.trim().is_empty() {
            (self.on_event)(Event::Rename(naming.id, name.into()));
        }
    }

    fn row(self: &Rc<Self>, id: &str) -> Row {
        let name = text("", "passage-name");
        let source = text("", "caption");
        let labels = gtk::Box::new(gtk::Orientation::Vertical, 2);
        labels.set_hexpand(true);
        for label in [&name, &source] {
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_max_width_chars(30);
            labels.append(label);
        }
        let disconnect = icon_button("list-remove-symbolic", "Remove connection");
        disconnect.set_valign(gtk::Align::Center);
        let weak = Rc::downgrade(self);
        let target = id.to_owned();
        disconnect.connect_clicked(move |_| {
            if let Some(list) = weak.upgrade() {
                (list.on_event)(Event::Disconnect(target.clone()));
            }
        });
        let details = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text("Passage details")
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let weak = Rc::downgrade(self);
        let target = id.to_owned();
        details.set_create_popup_func(move |button| {
            if let Some(list) = weak.upgrade()
                && let Some(saved) = (list.look_up)(&target)
            {
                button.set_popover(Some(&list.details(&saved)));
            }
        });
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        line.append(&labels);
        line.append(&disconnect);
        line.append(&details);
        let row = gtk::ListBoxRow::builder().child(&line).name(id).build();
        make_choosable(&row);
        self.list.append(&row);
        Row {
            row,
            name,
            source,
            disconnect,
            details,
        }
    }

    /// Where a passage is from, and what is to be known about that.
    fn source(&self, saved: &SavedPassage) -> String {
        let location = saved.locator.label();
        if self.is_lost(saved) {
            format!("Needs relinking · {location}")
        } else if saved.quotation.is_none() {
            format!("{location} · no quotation")
        } else {
            location
        }
    }

    fn describe(&self, entry: &Entry) {
        let rows = self.rows.borrow();
        let row = &rows[&entry.id];
        if row.name.text() == entry.name && row.source.text() == entry.source {
            return;
        }
        row.name.set_text(&entry.name);
        row.source.set_text(&entry.source);
        row.row.set_tooltip_text(Some(&entry.name));
        row.row.update_property(&[
            gtk::accessible::Property::Label(&entry.name),
            gtk::accessible::Property::Description(&entry.source),
        ]);
        let details = format!("Details of {}", entry.name);
        row.details
            .update_property(&[gtk::accessible::Property::Label(&details)]);
    }

    fn details(self: &Rc<Self>, saved: &SavedPassage) -> gtk::Popover {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
        column.add_css_class("passage-details");
        let source = text(&self.source(saved), "caption");
        source.set_wrap(true);
        source.set_max_width_chars(36);
        column.append(&source);
        if let Some(quotation) = &saved.quotation {
            let quote = gtk::TextView::builder()
                .editable(false)
                .cursor_visible(false)
                .wrap_mode(gtk::WrapMode::WordChar)
                .build();
            quote.buffer().set_text(&quotation.quote);
            quote.update_property(&[gtk::accessible::Property::Label("Saved quotation")]);
            let scroll = gtk::ScrolledWindow::builder()
                .child(&quote)
                .min_content_width(260)
                .min_content_height(60)
                .max_content_height(240)
                .propagate_natural_height(true)
                .build();
            column.append(&scroll);
        }
        let name = gtk::Entry::builder().text(&saved.label).build();
        name.update_property(&[gtk::accessible::Property::Label("Passage name")]);
        column.append(&text("Name", "caption-heading"));
        column.append(&name);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        actions.set_homogeneous(true);
        let connect = gtk::Button::with_label("Connect to notes");
        let delete = gtk::Button::with_label("Delete saved passage");
        delete.add_css_class("destructive-action");
        actions.append(&connect);
        actions.append(&delete);
        column.append(&actions);
        let popover = gtk::Popover::builder().child(&column).build();
        self.wire_details(&saved.id, &name, &popover, &connect, &delete);
        popover
    }

    /// Whatever closes the details keeps the name in the entry, except Escape.
    fn wire_details(
        self: &Rc<Self>,
        id: &str,
        name: &gtk::Entry,
        popover: &gtk::Popover,
        connect: &gtk::Button,
        delete: &gtk::Button,
    ) {
        let on = |act: fn(&Self, String)| {
            let weak = Rc::downgrade(self);
            let id = id.to_owned();
            move || {
                if let Some(list) = weak.upgrade() {
                    act(&list, id.clone());
                }
            }
        };
        let keep = on(|list, _| list.finish_naming());
        name.connect_activate(move |_| keep());
        let keep = on(|list, _| list.finish_naming());
        popover.connect_closed(move |_| keep());
        let connecting = on(|list, id| {
            list.finish_naming();
            (list.on_event)(Event::Connect(id));
        });
        connect.connect_clicked(move |_| connecting());
        let deleting = on(|list, id| {
            list.finish_naming();
            (list.on_event)(Event::Delete(id));
        });
        delete.connect_clicked(move |_| deleting());
        // The entry and its input method have the key first.
        let keys = gtk::EventControllerKey::new();
        let give_up = on(|list, _| {
            list.naming.take();
        });
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                give_up();
            }
            glib::Propagation::Proceed
        });
        popover
            .child()
            .expect("the content of the details")
            .add_controller(keys);
        self.naming.replace(Some(Naming {
            id: id.into(),
            name: name.clone(),
            popover: popover.clone(),
        }));
    }
}

/// What the native checks look at and do in place of the reader.
#[cfg(feature = "smoke")]
impl List {
    pub(super) fn list(&self) -> &gtk::ListBox {
        &self.list
    }

    pub(super) fn row_of(&self, id: &str) -> Option<gtk::ListBoxRow> {
        self.rows.borrow().get(id).map(|row| row.row.clone())
    }

    /// Opens the details and returns the entry with the name.
    pub(super) fn open_details(&self, id: &str) -> gtk::Entry {
        let button = self.rows.borrow()[id].details.clone();
        button.popup();
        let naming = self.naming.borrow();
        naming.as_ref().expect("open details").name.clone()
    }
}
