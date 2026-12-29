// Jedna strona = jeden plik = jeden widok. Widok powstaje przy nawigacji i ginie
// przy nastepnej, jak Loader w unisic/qml/Main.qml.
use gpui::{AnyView, App, AppContext as _, Entity};
use unisic_history::Entry;


#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Capture,
    Record,
    Clips,
    Edit,
    History,
    /// The files on a connected Funic server. In the rail only while one is connected.
    Funic,
    Servers,
    Settings,
}

impl Page {
    pub const RAIL: [Page; 7] = [
        Page::Capture,
        Page::Record,
        Page::Clips,
        Page::Edit,
        Page::History,
        Page::Funic,
        Page::Servers,
    ];
    pub const ALL: [Page; 8] = [
        Page::Capture,
        Page::Record,
        Page::Clips,
        Page::Edit,
        Page::History,
        Page::Funic,
        Page::Servers,
        Page::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Page::Capture => "Capture",
            Page::Record => "Record",
            Page::Clips => "Clips",
            Page::Edit => "Edit",
            Page::History => "History",
            Page::Funic => "Funic",
            Page::Servers => "Servers",
            Page::Settings => "Settings",
        }
    }

    /// `history` is the capture history Capture, Record and History show.
    pub fn view(self, history: &Entity<Vec<Entry>>, cx: &mut App) -> AnyView {
        match self {
            Page::Capture => cx.new(|cx| page_capture::CapturePage::new(history.clone(), cx)).into(),
            Page::Record => cx.new(|cx| page_record::RecordPage::new(history.clone(), cx)).into(),
            Page::Clips => cx.new(|cx| page_clips::ClipsPage::new(history.clone(), cx)).into(),
            Page::Edit => cx.new(|cx| page_edit::EditPage::new(history.clone(), page_capture::recent_act(history.clone()), cx)).into(),
            Page::History => cx.new(|cx| page_history::HistoryPage::new(history.clone(), cx)).into(),
            Page::Funic => cx.new(page_funic::FunicPage::new).into(),
            Page::Servers => cx.new(page_servers::ServersPage::new).into(),
            Page::Settings => cx.new(page_settings::SettingsPage::new).into(),
        }
    }
}
