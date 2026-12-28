const SIEGE: bool = true;
mod network;
mod sound;
thread_local! {static JOIN:RefCell<Option<Session>>=const{RefCell::new(None)};}
mod art;
mod country;
mod game;
mod siege;
mod ui;
mod view;
include!("app.rs");
