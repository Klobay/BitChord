//! Asks YouTube Music for a few pages and prints what came back: `ask [cookie]`.
use bcore::yt;
fn main() {
    yt::client::set_cookie(std::env::args().nth(1));
    let f = yt::home(None).unwrap();
    for s in &f.shelves { println!("{} [{:?}] {}", s.title, s.layout, s.items.iter().map(|i| &*i.title).collect::<Vec<_>>().join(", ")) }
    println!("chips {}, moods {:?}", f.chips.len(), yt::moods().unwrap().iter().map(|m| (m.title.clone(), m.items.len())).collect::<Vec<_>>());
    let r = yt::search("night", yt_filter(), true).unwrap();
    println!("search {:?}", r.rows.iter().take(5).map(|r| r.key()).collect::<Vec<_>>());
    let id = f.shelves.iter().flat_map(|s| &s.items).find_map(|i| i.browse.clone().filter(|b| b.starts_with("MPRE"))).unwrap();
    let a = yt::songs(&id).unwrap();
    println!("album {:?} {} songs, first by {:?} with {:?}", a.header.map(|h| h.title), a.songs.len(), a.songs[0].artist, a.songs[0].artists);
    let id = f.shelves.iter().flat_map(|s| &s.items).find_map(|i| i.browse.clone().filter(|b| b.starts_with("UC"))).unwrap();
    let a = yt::artist_full(&id).unwrap();
    println!("artist {:?} {} songs, {:?}", a.name, a.songs.len(), a.sections.iter().map(|s| (&*s.title, s.items.len())).collect::<Vec<_>>());
    if yt::client::signed_in() {
        println!("account {:?}", yt::account());
        let l = yt::library().unwrap();
        println!("library: {} liked, {:?}", l.liked.len(), l.shelves.iter().map(|s| (&*s.title, s.items.len())).collect::<Vec<_>>());
    }
}
fn yt_filter() -> bcore::model::Filter { bcore::model::Filter::All }
