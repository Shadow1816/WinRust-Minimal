from pathlib import Path
import shutil,tomllib,os
here=Path(__file__).resolve().parent
repo=here.parent
explorer=Path('plugins/rust-explorer')
src=explorer/'src'
def change(p,a,b):
    s=p.read_text('utf8')
    if s.count(a)!=1: raise RuntimeError(f'Unexpected WinRust source: {p} {a}')
    p.write_text(s.replace(a,b),'utf8',newline='\n')
def patch():
    out=src/'embedded'
    out.mkdir()
    for name in ['atomic.rs','mod.rs','state.rs','remote.rs','http.rs','tests.rs']:
        shutil.copyfile(here/name,out/name)
    (out/'version.txt').write_text(os.environ['RELEASE_VERSION'],encoding='ascii')
    cargo=explorer/'Cargo.toml'
    change(cargo,'windows-sys = { version = "0.61.2", features = [','windows-sys = { version = "0.61.2", features = ["Win32_Networking_WinHttp", ')
    lock=Path('Cargo.lock')
    data=tomllib.loads(lock.read_text('utf8'))
    # WinRust >= 0.9.0 already locks serde_json and its transitive dependencies.
    # Reuse the locked crate unchanged. Only older releases need extra packages.
    existing_json=[p for p in data['package'] if p['name']=='serde_json']
    if existing_json:
        import re
        assert len(existing_json)==1
        crate=existing_json[0]
        assert crate['source']=='registry+https://github.com/rust-lang/crates.io-index'
        assert re.fullmatch(r'1\.0\.[0-9]+',crate['version'])
        assert re.fullmatch(r'[0-9a-f]{64}',crate['checksum'])
    json_version=existing_json[0]['version'] if existing_json else '1.0.145'
    change(cargo,'[dependencies]\n',f'[dependencies]\nsha2 = "0.10.8"\nserde_json = "={json_version}"\n')
    sha=[p for p in data['package'] if p['name']=='sha2' and p['version'].startswith("0.10.")]
    assert len(sha)==1
    key='sha2 '+sha[0]['version'] if len([p for p in data['package'] if p['name']=='sha2'])>1 else 'sha2'
    s=lock.read_text('utf8')
    start=s.index('name = "rust-explorer"\n')
    part=s[start:s.index('[[package]]',start)]
    assert '"zip"' in part and '"sevenz-rust2",' in part
    libs=[
        ("itoa","1.0.19","3bd1574e617a9a6c1f8f8181bd7e841e1f20e4277607ef28945765188d6284d4"),
        ("ryu","1.0.23","9774ba4a74de5f7b1c1451ed6cd5285a32eddb5cccb8cc655a4e50009e06477f"),
        ("serde_json","1.0.145","402a6f66d8c709116cf22f558eab210f5a50187f702eb4d7e5ef38d9a7f1c79c"),
    ]
    text=s.replace(part,part.replace('"sevenz-rust2",','"serde_json",\n "sevenz-rust2",\n "'+key+'",'))
    for name,v,checksum in ([] if existing_json else libs):
        old=[i for i in data['package'] if i['name']==name]
        if old:
            if name=='serde_json':
                assert len(old)==1 and old[0]['version']==v and old[0]['checksum']==checksum
            continue
        text+=f'\n[[package]]\nname = "{name}"\nversion = "{v}"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "{checksum}"\n'
        if name=='serde_json':
            text+='dependencies = ["itoa","memchr","ryu","serde","serde_core"]\n'
    tomllib.loads(text)
    lock.write_text(text,'utf8',newline='\n')
    entry=src/'main.rs'
    change(entry,'fn main() {','mod embedded;\n\nfn main() {')
    guard='    runtime_guard::install();' in entry.read_text('utf8')
    m='    runtime_guard::install();' if guard else '    winrust_common::crash::log_panics("rust-explorer");'
    change(entry,m,m+'''
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--minimal-settings")) {
        return embedded::settings();
    }''')
    a='        while runtime_guard::next_message(&mut msg) {' if guard else '        while winrust_common::msg::next(&mut msg) {'
    change(entry,a,'''        if !desktop && !bin && !browser.is_null() { embedded::start(); }
'''+a+'''
            if msg.message == WM_KEYDOWN && msg.wParam == 0x7B && !browser.is_null()
                && GetAncestor(msg.hwnd, GA_ROOT) == browser && IsWindowEnabled(browser) != 0
                && GetKeyState(0x11) < 0 && GetKeyState(0x10) < 0 && GetKeyState(0x12) >= 0
            {
                if msg.lParam & (1 << 30) == 0 {
                    let _ = std::thread::Builder::new().spawn(embedded::settings);
                }
                continue;
            }''')
patch()
