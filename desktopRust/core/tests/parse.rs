//! Answers YouTube Music gives, cut down, and what must come of them.
use bcore::model::*;
use bcore::yt::parse;
use serde_json::{json, Value};

fn col(runs: Value) -> Value { json!({"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": runs}}}) }
fn pic(w: u32, h: u32) -> Value { json!({"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [{"url": "https://e.test/x.jpg", "width": w, "height": h}]}}}) }
fn play(id: &str, kind: Option<&str>) -> Value {
    let mut w = json!({"videoId": id});
    if let Some(k) = kind { w["watchEndpointMusicSupportedConfigs"] = json!({"watchEndpointMusicConfig": {"musicVideoType": k}}) }
    json!({"watchEndpoint": w})
}
fn row(id: &str, kind: Option<&str>, w: u32, h: u32, sub: Value) -> Value {
    json!({"musicResponsiveListItemRenderer": {
        "playlistItemData": {"videoId": id}, "thumbnail": pic(w, h),
        "overlay": {"musicItemThumbnailOverlayRenderer": {"content": {"musicPlayButtonRenderer": {"playNavigationEndpoint": play(id, kind)}}}},
        "flexColumns": [col(json!([{"text": "A title"}])), col(sub)]
    }})
}
fn link(text: &str, id: Option<&str>, page: &str) -> Value {
    let mut b = json!({"browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": page}}});
    if let Some(i) = id { b["browseId"] = i.into() }
    json!({"text": text, "navigationEndpoint": {"browseEndpoint": b}})
}
fn songs(rows: Vec<Value>) -> Vec<Song> { parse::songs(&json!({"contents": rows}), None) }
const EPISODE: &str = "MUSIC_VIDEO_TYPE_PODCAST_EPISODE";

#[test]
fn a_video_is_told_by_its_type_and_else_by_its_shape() {
    let by = || json!([{"text": "An artist"}]);
    let s = songs(vec![row("omv", Some("MUSIC_VIDEO_TYPE_OMV"), 400, 400, by()), row("atv", Some("MUSIC_VIDEO_TYPE_ATV"), 400, 225, by()), row("sq", None, 400, 400, by()), row("wide", None, 400, 225, by())]);
    assert_eq!(s.iter().map(|s| s.is_video).collect::<Vec<_>>(), [true, false, false, true]);
    let s = songs(vec![
        row("up", Some(EPISODE), 400, 400, json!([link("Vishal Mishra", None, "MUSIC_PAGE_TYPE_ARTIST")])),
        row("ep", Some(EPISODE), 400, 225, json!([link("A show", None, "MUSIC_PAGE_TYPE_PODCAST_SHOW_DETAIL_PAGE")])),
    ]);
    assert_eq!(s.iter().map(|s| (s.is_video, s.is_podcast)).collect::<Vec<_>>(), [(true, false), (false, true)]);
}

fn episode(id: &str, title: &str, time: &str) -> Value {
    json!({"musicMultiRowListItemRenderer": {
        "thumbnail": pic(853, 479), "onTap": play(id, Some(EPISODE)), "title": {"runs": [{"text": title}]},
        "playbackProgress": {"musicPlaybackProgressRenderer": {"durationText": {"runs": [{"text": " • "}, {"text": time}]}}}
    }})
}
#[test]
fn a_podcast_lists_its_episodes() {
    let page = json!({"contents": {"twoColumnBrowseResultsRenderer": {
        "tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {"contents": [{"musicResponsiveHeaderRenderer": {
            "title": {"runs": [{"text": "Huberman Lab"}]}, "subtitle": {}, "straplineTextOne": {"runs": [{"text": "Andrew Huberman"}]}}}]}}}}],
        "secondaryContents": {"sectionListRenderer": {"contents": [{"musicShelfRenderer": {
            "contents": [episode("a", "Ross Edgley", "2 hr 43 min"), episode("b", "Essentials", "34 min")],
            "continuations": [{"nextContinuationData": {"continuation": "PAGE2"}}]}}]}}
    }}});
    let show = parse::podcast(&page);
    assert_eq!(show.as_deref(), Some("Huberman Lab"));
    let s = parse::songs(&page, show.as_deref());
    assert_eq!(s.iter().map(|s| (&*s.artist, s.duration.as_deref().unwrap())).collect::<Vec<_>>(), [("Huberman Lab", "2:43:00"), ("Huberman Lab", "34:00")]);
    assert_eq!(parse::more(Some(&page)).as_deref(), Some("PAGE2"));
    let next = json!({"continuationContents": {"musicShelfContinuation": {"contents": [episode("c", "Emotions", "2 hr 9 min")]}}});
    assert!(parse::podcast(&next).is_none() && parse::playlist(&next).is_none());
}

#[test]
fn songs_people_uploaded_are_remembered() {
    let mut r = row("up1", None, 1, 1, json!([{"text": "x"}]));
    r["musicResponsiveListItemRenderer"]["menu"] = json!({"a": [{"musicDeletePrivatelyOwnedEntityCommand": {"entityId": "e"}}]});
    songs(vec![r, row("pub1", None, 1, 1, json!([])), row("up2", Some("MUSIC_VIDEO_TYPE_PRIVATELY_OWNED_TRACK"), 1, 1, json!([]))]);
    assert_eq!(["up1", "pub1", "up2"].map(parse::is_uploaded), [true, false, true]);
}

#[test]
fn an_appended_page_carries_on_the_playlist() {
    let r = |id: &str, set: &str| { let mut r = row(id, None, 1, 1, json!([{"text": "Artist"}])); r["musicResponsiveListItemRenderer"]["playlistItemData"]["playlistSetVideoId"] = set.into(); r };
    let page = json!({"onResponseReceivedActions": [{"appendContinuationItemsAction": {"continuationItems": [
        r("a", "SET1"), r("b", "SET2"), {"continuationItemRenderer": {"continuationEndpoint": {"continuationCommand": {"token": "PAGE3"}}}}]}}]});
    let p = parse::playlist(&page).unwrap();
    assert_eq!(p.songs.iter().map(|s| s.set_id.as_deref().unwrap()).collect::<Vec<_>>(), ["SET1", "SET2"]);
    assert_eq!(p.more.as_deref(), Some("PAGE3"));
}

fn panel(id: &str, kind: &str, by: &str) -> Value {
    json!({"playlistPanelVideoRenderer": {"videoId": id, "title": {"runs": [{"text": "Song"}]}, "longBylineText": {"runs": [{"text": by}]}, "navigationEndpoint": play(id, Some(kind))}})
}
fn pair(a: Value, b: Value, seg: Option<[i64; 3]>) -> Value {
    let mut c = json!({"counterpartRenderer": b});
    if let Some([f, t, d]) = seg { c["segmentMap"] = json!({"segment": [{"primaryVideoStartTimeMilliseconds": f.to_string(), "counterpartVideoStartTimeMilliseconds": t, "durationMilliseconds": d}]}) }
    json!({"contents": [{"playlistPanelVideoWrapperRenderer": {"primaryRenderer": a, "counterpart": [c]}}]})
}
#[test]
fn a_song_and_its_video() {
    let video = || panel("omv1", "MUSIC_VIDEO_TYPE_OMV", "Artist • 10M views");
    let audio = || panel("atv1", "MUSIC_VIDEO_TYPE_ATV", "Artist • Album • 2024");
    let q = pair(video(), audio(), Some([12_000, 0, 180_000]));
    let (s, map) = parse::version_pair(&q, "omv1", true).unwrap();
    assert_eq!((&*s.id, s.is_video, map.unwrap().map(42_000)), ("atv1", false, 30_000));
    let (s, map) = parse::version_pair(&q, "atv1", false).unwrap();
    assert_eq!((&*s.id, s.is_video, map.unwrap().map(30_000)), ("omv1", true, 42_000));
    let (s, map) = parse::version_pair(&pair(audio(), video(), Some([0, 12_000, 180_000])), "omv1", true).unwrap();
    assert_eq!((&*s.id, map.unwrap().map(42_000)), ("atv1", 30_000));
    assert!(parse::version_pair(&pair(audio(), video(), None), "atv1", true).is_none());
    assert!(parse::version_pair(&pair(video(), audio(), None), "omv1", true).unwrap().1.is_none());
    assert!(parse::version_pair(&json!({"contents": [video()]}), "omv1", true).is_none());
    assert_eq!(parse::queue(&q, parse::Prefer::Audio).iter().map(|s| &*s.id).collect::<Vec<_>>(), ["atv1"]);
}
#[test]
fn time_outside_the_shared_stretches() {
    let m = TimeMap::new(vec![(90_000, 60_000, 60_000), (10_000, 0, 60_000)]).unwrap();
    assert_eq!([3_000, 60_000, 80_000, 120_000, 200_000].map(|t| m.map(t)), [0, 50_000, 60_000, 90_000, 120_000]);
    assert_eq!(m.inverted().map(90_000), 120_000);
}
#[test]
fn chips_that_narrow_home() {
    let chip = |t: &str, p: Option<&str>, id: &str| { let mut b = json!({"browseId": id}); if let Some(p) = p { b["params"] = p.into() } json!({"chipCloudChipRenderer": {"text": {"runs": [{"text": t}]}, "navigationEndpoint": {"browseEndpoint": b}}}) };
    let home = json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {"contents": [], "header": {"chipCloudRenderer": {"chips": [
        chip("Podcasts", Some("p"), "FEmusic_home"), chip("Else", Some("x"), "FEmusic_explore"), chip("Bare", None, "FEmusic_home"), chip("Podcasts", Some("q"), "FEmusic_home")]}}}}}}]}}});
    assert_eq!(parse::chips(&home), [Chip { title: "Podcasts".into(), params: "p".into() }]);
}
#[test]
fn suggestions_bring_songs_and_artists_but_no_videos() {
    let said = |q: &str| json!({"searchSuggestionRenderer": {"suggestion": {"runs": [{"text": q}]}, "navigationEndpoint": {"searchEndpoint": {"query": q}}}});
    let mut artist = row("", None, 120, 120, json!([{"text": "206M monthly audience"}]));
    artist["musicResponsiveListItemRenderer"]["navigationEndpoint"] = link("", Some("UCr"), "MUSIC_PAGE_TYPE_ARTIST")["navigationEndpoint"].clone();
    let r = json!({"contents": [said("radiohead"), said("radiohead creep"), artist, row("let", None, 120, 120, json!([{"text": "Song • Radiohead • 216M plays"}])), row("vid", None, 400, 225, json!([{"text": "Video • Radiohead • 1B views"}]))]});
    assert_eq!(parse::suggestions(&r), ["radiohead", "radiohead creep"]);
    let (rows, _) = parse::search(&r, false);
    assert_eq!(rows.iter().map(Found::key).collect::<Vec<_>>(), ["b:UCr", "v:let"]);
    assert!(matches!(&rows[1], Found::Track(s) if s.artist == "Radiohead"));
}
#[test]
fn everyone_credited_is_listed_once() {
    let a = |n: &str, i: &str| ArtistRef { name: n.into(), id: Some(i.into()) };
    let s = |artist: &str, id: Option<&str>, artists: Vec<ArtistRef>| Song { artist: artist.into(), artist_id: id.map(Into::into), artists, ..Song::default() }.openable_artists();
    assert_eq!(s("A, B & C", Some("a"), vec![a("A", "a"), a("B", "b"), a("C", "c")]).len(), 3);
    assert_eq!(s("Lisa", Some("lisa"), vec![]), [a("Lisa", "lisa")]);
    assert_eq!(s("Beyoncé", Some("beyonce"), vec![a("Beyonce", "beyonce-1"), a("BEYONCÉ", "beyonce-2")]), [a("Beyonce", "beyonce-1")]);
    assert_eq!(s("A, B", Some("a"), vec![a("A", "a"), ArtistRef { name: "B".into(), id: None }]), [a("A", "a")]);
}
#[test]
fn moving_songs_takes_as_few_moves_as_it_can() {
    let v = |s: &str| s.chars().map(String::from).collect::<Vec<_>>();
    for (from, to, most) in [("abcd", "bcda", 1), ("abcd", "dabc", 1), ("abcde", "edcba", 4), ("abc", "abc", 0), ("abc", "abd", 0)] {
        let moves = playlist_moves(&v(from), &v(to));
        assert_eq!(moves.len(), most, "{from} {to}");
        let mut now = v(from);
        for (m, before) in &moves { now.retain(|x| x != m); let at = before.as_ref().map_or(now.len(), |b| now.iter().position(|x| x == b).unwrap()); now.insert(at, m.clone()) }
        if most > 0 { assert_eq!(now, v(to)) }
    }
}
#[test]
fn addresses_of_pictures() {
    assert_eq!(art(Some("https://lh3.googleusercontent.com/a=w226-h226-l90-rj"), 480), "https://lh3.googleusercontent.com/a=w480-h480-l90-rj");
    assert_eq!(art(Some("https://yt3.ggpht.com/a=s88-c"), 160), "https://yt3.ggpht.com/a=s160-c");
    assert_eq!(art(Some("https://i.ytimg.com/vi/x/hqdefault.jpg?sqp=1"), 1200), "https://i.ytimg.com/vi/x/maxresdefault.jpg");
    assert_eq!(thumb_fallback("https://i.ytimg.com/vi/x/maxresdefault.jpg").as_deref(), Some("https://i.ytimg.com/vi/x/hqdefault.jpg"));
    assert_eq!([duration_ms(Some("3:07")), duration_ms(Some("1:02:03")), duration_ms(Some("x"))], [187_000, 3_723_000, 0]);
}
