//! Links on the page and the table of contents, which is made of links too.
use super::*;

const MAX_ENTRIES: usize = 3000;
const MAX_DEPTH: u32 = 20;

/// Where a link leads.
enum Destination {
    Place(Place),
    Address(String),
    OtherFile,
}

impl Pdf {
    pub(super) fn wire_links(self: &Rc<Self>, document: &document::Document) {
        // Papers may pass no origin, which the generated binding cannot
        // represent. The link itself is always there.
        let weak = Rc::downgrade(self);
        self.view
            .connect_local("handle-link", false, move |values| {
                if let Some(pdf) = weak.upgrade()
                    && !pdf.is_moving()
                    && let Some(link) = values.get(1).and_then(|v| v.get::<document::Link>().ok())
                    && let Some(action) = link.action()
                {
                    pdf.follow_link(&action);
                    pdf.let_papers_finish();
                }
                None
            });
        self.view.connect_external_link(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_, action| pdf.follow_link(action)
        ));

        // Papers' outline job assumes a non-null links model.
        if !document
            .dynamic_cast_ref::<document::DocumentLinks>()
            .is_some_and(|links| links.has_document_links())
        {
            return;
        }
        let weak = Rc::downgrade(self);
        self.outline.replace(Some(Job::start(
            papers::JobLinks::new(document),
            papers::JobPriority::PriorityLow,
            move |job| {
                let Some(pdf) = weak.upgrade() else {
                    return;
                };
                let (mut entries, mut links) = (Vec::new(), Vec::new());
                if let Some(model) = job.model() {
                    collect(&model, 0, &mut entries, &mut links);
                }
                pdf.contents.replace(links);
                pdf.emit(Event::Contents(entries));
            },
        )));
    }

    /// The reader chose a link on the page.
    fn follow_link(self: &Rc<Self>, action: &document::LinkAction) {
        let destination = self.destination(action);
        if matches!(destination, Some(Destination::Place(_))) {
            let from = self.location();
            self.moved();
            self.emit(Event::Jump { from: Some(from) });
        }
        self.lead_to(destination);
    }

    pub(super) fn goto_entry(self: &Rc<Self>, index: usize) {
        let action = self.contents.borrow().get(index).and_then(|l| l.action());
        self.lead_to(action.and_then(|action| self.destination(&action)));
    }

    fn lead_to(self: &Rc<Self>, destination: Option<Destination>) {
        match destination {
            Some(Destination::Place(place)) => self.go(place),
            Some(Destination::Address(href)) => self.emit(Event::External { href }),
            Some(Destination::OtherFile) => self.emit(Event::Notice {
                message: "This link leads to another file, which Readero does not open.".into(),
            }),
            None => {}
        }
    }

    fn destination(&self, action: &document::LinkAction) -> Option<Destination> {
        use document::LinkActionType as Type;
        match action.action_type() {
            Type::GotoDest => self.place_of(&action.dest()?).map(Destination::Place),
            Type::Named => {
                let page = match action.name()?.to_ascii_lowercase().as_str() {
                    "firstpage" => 0,
                    "prevpage" => self.page() - 1,
                    "nextpage" => self.page() + 1,
                    "lastpage" => self.pages() - 1,
                    _ => return None,
                };
                (0..self.pages())
                    .contains(&page)
                    .then(|| Destination::Place(self.top_of(page)))
            }
            Type::ExternalUri => Some(Destination::Address(action.uri()?.into())),
            Type::GotoRemote | Type::Launch => Some(Destination::OtherFile),
            _ => None,
        }
    }

    fn place_of(&self, target: &document::LinkDest) -> Option<Place> {
        use document::LinkDestType as Type;
        let document = self.model.document()?;
        let page = match target.dest_type() {
            Type::Named => {
                let found = document
                    .dynamic_cast_ref::<document::DocumentLinks>()?
                    .find_link_dest(&target.named_dest()?)?;
                // A name for another name would never end.
                return (found.dest_type() != Type::Named)
                    .then(|| self.place_of(&found))
                    .flatten();
            }
            Type::PageLabel => document.find_page_by_label(&target.page_label()?)?,
            _ => target.page(),
        };
        if !(0..document.n_pages()).contains(&page) {
            return None;
        }
        let (top, has_top) = target.top();
        let (left, has_left) = target.left();
        let mut place = self.top_of(page);
        if has_top && matches!(target.dest_type(), Type::Xyz | Type::Fith | Type::Fitr) {
            (place.y, place.viewport_y) = (top.max(0.0), 0.0);
        }
        if has_left && matches!(target.dest_type(), Type::Xyz | Type::Fitv | Type::Fitr) {
            place.x = left.max(0.0);
        }
        Some(place)
    }
}

fn collect(
    model: &gio::ListModel,
    depth: u32,
    entries: &mut Vec<Entry>,
    links: &mut Vec<document::Link>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    for outline in model
        .iter::<document::Outlines>()
        .map_while(std::result::Result::ok)
    {
        if entries.len() >= MAX_ENTRIES {
            return;
        }
        if let Some(link) = outline.link() {
            entries.push(Entry {
                // The label of an outline is that of its page.
                label: link
                    .title()
                    .filter(|title| !title.trim().is_empty())
                    .map_or_else(|| "Untitled section".into(), Into::into),
                depth,
                target: Target::Entry(links.len()),
            });
            links.push(link);
        }
        if let Some(children) = outline.children() {
            collect(&children, depth + 1, entries, links);
        }
    }
}
