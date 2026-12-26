from pathlib import Path
src = Path("plugins/rust-explorer/src/ui")
def change(name, before, after):
    path = src / name
    body = path.read_text(encoding="utf-8")
    assert body.count(before) == 1, (name, before)
    path.write_text(body.replace(before, after), encoding="utf-8", newline="\n")
change("mod.rs", "pub const STATUS_H: i32 = 26;", "pub const STATUS_H: i32 = 0;")
change("status.rs", "    let strip = rc(0, cr.bottom - sc(STATUS_H), cr.right, cr.bottom);\n    let bg", """    if STATUS_H == 0 {
        EndPaint(h, &ps);
        return;
    }
    let strip = rc(0, cr.bottom - sc(STATUS_H), cr.right, cr.bottom);
    let bg""")
change("status.rs", "pub unsafe fn status_dirty(h: HWND) {", """pub unsafe fn status_dirty(h: HWND) {
    if STATUS_H == 0 { return; }""")
p = src / "list_draw.rs"
s = p.read_text(encoding="utf-8")
start = s.index("            // The Explorer list theme draws column lines")
end = s.index("            if n == 0 {",start)
dividers = s[start:end]
assert ("for k in 0..4" in dividers or "for w in cw {" in dividers)
assert "clear_below_rows" not in dividers and "cr.bottom), pal().line" in dividers
p.write_text(s[:start]+s[end:],encoding="utf-8",newline="\n")
print("No footer, no footer redraws, no dividers drawn across the file list.")
# Remove exactly the eight file-operation buttons from WinRust's folder windows.
# Both painting and hit-testing use this layout. A zero New rectangle and an
# empty command vector are the upstream representations of hidden buttons.
from pathlib import Path

def patch_minimal_toolbar():
    ui = Path("plugins/rust-explorer/src/ui")
    layout_path, tests_path = ui / "layout.rs", ui / "tests.rs"
    layout = layout_path.read_text(encoding="utf-8")
    tests = tests_path.read_text(encoding="utf-8")
    paint = (ui / "paint.rs").read_text(encoding="utf-8")
    def require(source, anchor):
        if source.count(anchor) != 1:
            raise RuntimeError("Unexpected WinRust toolbar source: " + anchor[:85])
    for anchor in ("if l.new.right > l.new.left {", "for (i, r) in l.cmds.iter().enumerate() {"):
        require(paint, anchor)
    for anchor in ("(NEW, &l.new)", "for (i, r) in l.cmds.iter().enumerate() {",
                   "rc(cmds.last().map_or(start, |r| r.right + sc(8)), by0, search.left - sc(8), by1)"):
        require(layout, anchor)
    adaptive = "fn separate_address(" in layout
    if adaptive:
        boundary = "fn separate_address(cw: i32) -> bool { cw < sc(1100) }"
        require(layout, boundary)
        require(layout, "let start = new.right.max(left - gap) + sc(8);")
        require(layout, "let new = if can_new && slots >= 9 {")
        # With file commands removed, 8 navigation buttons, gaps and 120px
        # for the address fit from 480px. Keep the extra row below that width.
        layout = layout.replace(boundary, boundary.replace("1100", "480"))
        test_boundary = "let boundary = sc(1100);"
        require(tests, test_boundary)
        require(tests, "for cw in [sc(520), sc(760), boundary - 1]")
        tests = tests.replace(test_boundary, "let boundary = sc(480);").replace(
            "for cw in [sc(520), sc(760), boundary - 1]", "for cw in [sc(240), sc(340), boundary - 1]")
        commands = "let cmds: Vec<RECT> = if drives || slots < 8 {"
        hidden_commands = "let cmds: Vec<RECT> = if !SHOW_FILE_COMMANDS || drives || slots < 8 {"
    else:
        require(layout, "let start = if can_new { new.right } else { reload.right } + sc(8);")
        require(layout, "let new = if can_new { let l = reload.right + sc(6); rc(l, by0, l + new_button_w(), by1) } else { rc(0, 0, 0, 0) };")
        commands = "let cmds: Vec<RECT> = if cw >= sc(900) && !drives {"
        hidden_commands = "let cmds: Vec<RECT> = if SHOW_FILE_COMMANDS && cw >= sc(900) && !drives {"
    state = "    let (can_new, drives) = ST.with(|s| s.try_borrow().map_or((false, false), |s| (can_create(&s.dir), this_pc(&s.dir))));"
    require(layout, state)
    require(layout, commands)
    layout = layout.replace(state, """    // Minimal: give the entire command area to the address editor.
    const SHOW_FILE_COMMANDS: bool = false;
    let (can_new, drives) = if SHOW_FILE_COMMANDS {
        ST.with(|s| s.try_borrow().map_or((false, false), |s| (can_create(&s.dir), this_pc(&s.dir))))
    } else { (false, false) };""")
    layout = layout.replace(commands, hidden_commands)
    # Keep upstream tests in agreement with the minimalist layout.
    begin = "    fn new_button_sits_between_reload_and_the_command_buttons() {"
    end = '        assert_eq!((pc.new.left, pc.new.right), (0, 0), "no New button in This PC");\n    }'
    require(tests, begin)
    require(tests, end)
    a, b = tests.index(begin), tests.index(end) + len(end)
    if a >= b or tests[a:b].count("fn ") != 1:
        raise RuntimeError("Unexpected toolbar test boundaries")
    tests = tests[:a] + r'''    fn file_commands_are_hidden_and_address_fills_the_gap() {
        for dpi in [96, 120, 144, 192] {
            set_dpi(dpi);
            for dir in [PathBuf::from(r"C:\Users"), PathBuf::from(THIS_PC)] {
                ST.with_borrow_mut(|st| st.dir = dir);
                for width in [700, 899, 900, 979, 980, 1440] {
                    let l = layout(sc(width), 1);
                    assert_eq!((l.new.left, l.new.top, l.new.right, l.new.bottom), (0, 0, 0, 0));
                    assert!(l.cmds.is_empty());
                    assert_eq!(l.pill.left, l.reload.right + sc(8));
                    assert_eq!(l.pill.right, l.search.left - sc(8));
                    assert!(l.pill.right - l.pill.left >= sc(120));
                    let y = (l.pill.top + l.pill.bottom) / 2;
                    assert_eq!(hit(&l, (l.reload.left + l.reload.right) / 2, y), RELOAD);
                    assert_eq!(hit(&l, (l.search.left + l.search.right) / 2, y), SEARCH);
                    assert_eq!(hit(&l, (l.plus.left + l.plus.right) / 2, (l.plus.top + l.plus.bottom) / 2), PLUS);
                    for x in l.pill.left..l.pill.right {
                        assert_eq!(hit(&l, x, y), NONE);
                    }
                }
            }
        }
        set_dpi(96);
    }''' + tests[b:]
    layout_path.write_text(layout, encoding="utf-8", newline="\n")
    tests_path.write_text(tests, encoding="utf-8", newline="\n")
    print("New, Cut, Copy, Paste, Rename, Delete and both PowerShell buttons hidden.")

patch_minimal_toolbar()

# These are defaults of the Minimal edition. The stock edition can update its
# own preferences or migrate folders.txt without changing the Minimal view.
src=src.parent
change("folders.rs", "    *DEFAULT.get_or_init(|| (thumbs_marker().exists(), saved_thumb_size()))",
       "    *DEFAULT.get_or_init(|| (true, viewmode::SMALL))")
if "resolve(&c.v, &c.index, dir, default_view())" in (src / "folders.rs").read_text("utf-8"):
    change("folders.rs","resolve(&c.v, &c.index, dir, default_view())",
           "(resolve(&c.v, &c.index, dir, default_view()).0, default_view())")
else:
    change("folders.rs", "(f.sort.unwrap_or(default_sort), f.view.unwrap_or_else(default_view))",
           "(f.sort.unwrap_or(default_sort), default_view())")
change("handlers/mod.rs", "            compact::set(compact_marker().exists());",
       "            compact::set(true);")
# A previous stock window must not take over a Minimal open request when the
# one-window preference is enabled. Keep the existing class for shell support.
change("handlers/mod.rs", "            let (thumbs, size) = folders::default_view();",
       '''            let _ = SetPropW(h, w("WinRust.Minimal.Window").as_ptr(), h as _);
            let (thumbs, size) = folders::default_view();''')
change("startup.rs",'''        let open = FindWindowW(w("RustExplorer").as_ptr(), ptr::null());
        if open.is_null() { return false; }''',
       '''        let mut open: HWND = ptr::null_mut();
        loop {
            open = FindWindowExW(ptr::null_mut(), open, w("RustExplorer").as_ptr(), ptr::null());
            if open.is_null() { return false; }
            if !GetPropW(open, w("WinRust.Minimal.Window").as_ptr()).is_null() { break; }
        }''')
