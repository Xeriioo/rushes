//! What is open, focused and typed. The only thing that decides what is on screen: `layout()` reads it, nothing else.

use library::model::Sort;
use library::{Kind, Library};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Home,
    Title,
    Play,
    End,
    Find,
    Hello,
}

/// What the drawer holds when it is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Home,
    Films,
    Series,
    Collections,
    Requests,
    ThisPc,
    Settings,
    Person,
}

impl Page {
    pub fn is_wall(self) -> bool {
        matches!(self, Self::Films | Self::Series)
    }

    /// Position in the rail, where 0 is the search.
    pub fn tab(self) -> usize {
        match self {
            Self::Home | Self::Person => 1,
            Self::Films => 2,
            Self::Series => 3,
            Self::Collections => 4,
            Self::Requests => 5,
            Self::ThisPc => 6,
            Self::Settings => 7,
        }
    }

    pub fn from_tab(tab: usize) -> Self {
        match tab {
            2 => Self::Films,
            3 => Self::Series,
            4 => Self::Collections,
            5 => Self::Requests,
            6 => Self::ThisPc,
            7 => Self::Settings,
            _ => Self::Home,
        }
    }
}

/// Where a title page was opened from, to go back there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub open: bool,
    pub page: Page,
    pub sy: f32,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub view: View,
    pub open: bool,
    /// The strip of scenes is up during playback.
    pub scenes: bool,
    /// The title in the picture.
    pub current: usize,
    /// Titles of the row, and the one that stands out.
    pub row: Vec<usize>,
    pub focus: usize,
    pub page: Page,
    /// Titles whose posters the open page shows.
    pub list: Vec<usize>,
    /// Changes when `list` does, so that new posters appear instead of scrolling in.
    pub list_version: u64,
    pub query: String,
    pub sort: Sort,
    /// Scroll of the row and of the open page.
    pub sx: f32,
    pub sy: f32,
    /// Everything left, only the film stays.
    pub idle: bool,
    /// Title under the pointer in an open page.
    pub hot: Option<usize>,
    pub rail_open: bool,
    pub from: Option<Place>,
    /// Top of the line of recent posters in the home page.
    pub recent_top: f32,
    /// Tab of the title page.
    pub tab: usize,
}

impl State {
    pub fn focus(&mut self, k: usize) {
        self.focus = k.min(self.row.len().saturating_sub(1));
        if let Some(&title) = self.row.get(self.focus) {
            self.current = title;
        }
    }

    /// Opens a page of the drawer. Choosing the page that is already at rest opens it, as the prototype does.
    pub fn go(&mut self, page: Page) {
        let again = self.view == View::Home && !self.open && self.page == Page::Home;
        self.view = View::Home;
        self.scenes = false;
        self.page = page;
        self.open = page != Page::Home || again;
        self.sy = 0.;
        self.query.clear();
        self.hot = None;
        self.from = None;
        self.idle = false;
    }

    /// The library was read again: titles have new numbers. `to` says which, or None for one that is gone.
    pub fn renumber(&mut self, to: impl Fn(usize) -> Option<usize>, row: Vec<usize>) {
        let current = to(self.current);
        self.row = row;
        // The poster that stands out stays the same film, wherever it went in the row.
        self.focus = current.and_then(|c| self.row.iter().position(|&t| t == c)).unwrap_or(self.focus);
        self.focus = self.focus.min(self.row.len().saturating_sub(1));
        self.current = match current {
            Some(title) => title,
            None => self.row.get(self.focus).copied().unwrap_or(0),
        };
        if current.is_none() && self.view == View::Title {
            self.view = View::Home;
        }
        self.hot = self.hot.and_then(&to);
        // The same posters in the same places must not appear again.
        self.list = self.list.iter().filter_map(|&t| to(t)).collect();
    }

    pub fn close_drawer(&mut self) {
        self.open = false;
        self.page = Page::Home;
        self.sy = 0.;
        self.hot = None;
        self.query.clear();
    }

    pub fn open_title(&mut self, title: usize) {
        self.from = Some(Place { open: self.open, page: self.page, sy: self.sy });
        self.current = title;
        if let Some(k) = self.row.iter().position(|&t| t == title) {
            self.focus = k;
        }
        self.view = View::Title;
        self.open = false;
        self.idle = false;
        self.hot = None;
        self.tab = 0;
    }

    /// Leaves the title page for where it was opened from.
    pub fn leave_title(&mut self) {
        self.view = View::Home;
        self.scenes = false;
        match self.from.take() {
            Some(place) => (self.open, self.page, self.sy) = (place.open, place.page, place.sy),
            None => self.open = false,
        }
        if !self.open {
            self.focus(self.focus);
        }
    }

    /// Recomputes the posters of the open page.
    pub fn refresh(&mut self, library: &Library, recent: &[usize]) {
        let list = match self.page {
            Page::Films => library.wall(Kind::Film, &self.query, self.sort),
            Page::Series => library.wall(Kind::Series, &self.query, self.sort),
            Page::Home => recent.to_vec(),
            _ => Vec::new(),
        };
        if list != self.list {
            self.list = list;
            self.list_version += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> State {
        State { row: vec![4, 5, 6], ..Default::default() }
    }

    #[test]
    fn a_title_opened_from_a_wall_returns_to_it() {
        let mut s = home();
        s.go(Page::Films);
        s.sy = 500.;
        s.open_title(9);
        assert_eq!((s.view, s.open, s.current), (View::Title, false, 9));
        s.leave_title();
        assert_eq!((s.view, s.open, s.page, s.sy), (View::Home, true, Page::Films, 500.));
    }

    #[test]
    fn a_title_opened_from_the_row_returns_to_it() {
        let mut s = home();
        s.focus(1);
        s.open_title(5);
        s.leave_title();
        assert_eq!((s.view, s.open, s.current, s.focus), (View::Home, false, 5, 1));
    }

    #[test]
    fn home_opens_on_the_second_press() {
        let mut s = home();
        s.go(Page::Series);
        s.go(Page::Home);
        assert!(!s.open);
        s.go(Page::Home);
        assert!(s.open);
    }
}
