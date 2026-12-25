//! Exercise the shipped Lua handlers with synthetic API responses, without an account.
#![cfg(feature = "lua")]

const PLUGIN: &str = include_str!("../src/plugins/testdata/yandex-music/main.lua");

fn run(test: &str) {
    let lua = mlua::Lua::new();
    lua.load("jarvis = {norm = function(s) return s end, urlencode = function(s) return s end}")
        .exec()
        .unwrap();
    // Keep the mocks in the same lexical scope as the local API functions.
    let (body, _) = PLUGIN.rsplit_once("\nreturn {").expect("plugin exports");
    lua.load(format!("{body}\n{test}")).exec().unwrap();
}

#[test]
fn editorial_playlists_precede_limit_and_covers_survive_feed_merging() {
    run(r#"
local base="avatars.yandex.net/get-music/"
local personal={title="test",owner={uid=13,login="any", name="Яндекс Музыка"},kind=2,trackCount=10}
local blog={title="Yandex",owner={uid=103372440},kind=5,cover={itemsUri={base.."1/%%"}}}
local official={title="Yandex #2",owner={login="music-blog"},uid=123,kind=1,coverUri="//"..base.."2/%%"}
local mix={title="mix",kind=9,ogImage=base.."3/%%",trackCount=2}
account_status=function()return {uid=13}end
api_request=function(_,path)
 if path:find("^/search") then return {playlists={results={personal,blog,official}}} end
 if path=="/feed" then return {generatedPlaylists={{data=personal,cover={uri=base.."4/%%"}},{data=mix}}} end
 assert(path=="/users/13/playlists/list")
 return {personal}
end
local found=api_search("test",2,"playlist")
assert(#found==2 and found[1].ID=="103372440:5" and found[2].ID=="123:1")
assert(found[1].Art=="https://"..base.."1/400x400" and found[2].Thumb=="https://"..base.."2/400x400")
local pls=api_playlists()
assert(#pls==2 and pls[1].Thumb=="https://"..base.."4/400x400" and pls[2].Art=="https://"..base.."3/400x400")
assert(playlist_cover({tracks={{track={coverUri=base.."5/%%"}}}})=="https://"..base.."5/400x400")
assert(playlist_cover({cover="https://"..base.."6/%%"})=="https://"..base.."6/400x400")
assert(playlist_cover({cover={}})=="")
"#);
}

#[test]
fn stale_queue_indexes_do_not_consume_a_different_track() {
    run(r#"
state.queue={{ID="a"},{ID="b"}}
state.related={{ID="z"}}
start_track=function(t) state.track=t end
ok_reply=function(t) return t end
local function choose(index,id) return music({op="queue_play",args={index=index,expected=id}}) end
assert(not pcall(choose,1,"a") and #state.queue==2)
assert(choose(1,"b").ID=="b" and #state.queue==1 and state.queue[1].ID=="a")
assert(not pcall(choose,1,"b") and #state.related==1)
assert(choose(1,"z").ID=="z" and #state.related==0)
"#);
}

#[test]
fn player_resume_keeps_the_track_and_uses_the_shared_mp3_decoder() {
    run(r#"
state.radio=false
state.accounts={{id="a",token="test",label="",aliases={},voiceprint_id=""}}
state.default_account_id="a"
api_track_by_id=function(id) return { ID=id, Title="Test", Duration=90 } end
resolve_stream_url=function(id) return "https://music.example/"..id end
record_history=function() end
ok_reply=function(value) return value end
local gen,stops=0,0
jarvis.audio={
 play=function(url,opts)
   assert(url=="https://music.example/123" and opts.duration==90)
   assert(opts.start_sec==(gen==0 and 0 or 12.5))
   gen=gen+1
   return {generation=gen}
 end,
 state=function() return {generation=gen,playing=true,pos=12.5,dur=90} end,
 stop=function() stops=stops+1 end,
}
music({op="play_id",args={id="123"}})
on_tick()
assert(gen==1 and state.phase=="playing" and state.pos==12.5)
music({op="pause"})
assert(stops==1 and state.phase=="paused")
music({op="resume"})
on_tick()
assert(gen==2 and state.phase=="playing" and state.track.ID=="123")
"#);
}

#[test]
fn parse_album_item_resolves_editorial_helper_and_artists() {
    run(r#"
local album = parse_album_item({
    id = 42,
    title = "Test Album",
    year = 2026,
    trackCount = 10,
    artists = {{name = "Artist A"}, {name = "Artist B"}},
    coverUri = "avatars.yandex.net/get-music/1/%%",
})
assert(album ~= nil and album.ID == "42" and album.Title == "Test Album")
assert(album.Author == "Artist A, Artist B" and album.Art == "https://avatars.yandex.net/get-music/1/400x400")
local ed = parse_album_item({
    id = 43,
    title = "Editorial Album",
    owner = { login = "music-blog" },
})
assert(ed ~= nil and ed.Author == "Яндекс Музыка")
"#);
}
