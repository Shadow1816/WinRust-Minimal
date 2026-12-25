from pathlib import Path
import ctypes as C, ctypes.wintypes as W, subprocess, os, sys, time, json, hashlib
u=C.WinDLL("user32", use_last_error=True)
u.SetProcessDPIAware()
H=W.HWND
u.FindWindowExW.argtypes=[H,H,W.LPCWSTR,W.LPCWSTR]
u.FindWindowExW.restype=H
u.GetWindowThreadProcessId.argtypes=[H,C.POINTER(W.DWORD)]
u.GetClientRect.argtypes=[H,C.POINTER(W.RECT)]
u.GetWindowRect.argtypes=[H,C.POINTER(W.RECT)]
u.ClientToScreen.argtypes=[H,C.POINTER(W.POINT)]
u.PostMessageW.argtypes=[H,W.UINT,W.WPARAM,W.LPARAM]
u.IsWindowVisible.argtypes=[H]
u.SendMessageTimeoutW.argtypes=[H,W.UINT,W.WPARAM,W.LPARAM,W.UINT,W.UINT,C.POINTER(C.c_size_t)]
u.SetWindowPos.argtypes=[H,H,C.c_int,C.c_int,C.c_int,C.c_int,W.UINT]
u.GetDpiForWindow.argtypes=[H]
u.GetPropW.argtypes=[H,W.LPCWSTR]
u.GetPropW.restype=H
def address_left(h):
    chrome=u.FindWindowExW(h,None,"RxChrome",None)
    if not chrome:return None
    edit=u.FindWindowExW(chrome,None,"Edit",None)
    if not edit:return None
    r=W.RECT()
    origin=W.POINT()
    if not u.GetWindowRect(edit,C.byref(r)) or not u.ClientToScreen(chrome,C.byref(origin)):return None
    return r.left-origin.x
def children(parent,cls):
    prev=None
    for _ in range(60):
        h=u.FindWindowExW(parent,prev,cls,None)
        if not h or h==prev: break
        prev=h
        yield h
def getmain(pid):
    for h in children(None,'RustExplorer'):
        p=W.DWORD()
        u.GetWindowThreadProcessId(h,C.byref(p))
        if p.value==pid and u.IsWindowVisible(h): return h
def inspect(h):
    rect=W.RECT()
    origin=W.POINT()
    if not u.GetClientRect(h,C.byref(rect)) or not u.ClientToScreen(h,C.byref(origin)):return None
    for kid in children(h,"SysListView32"):
        if not u.IsWindowVisible(kid):continue
        pos=W.RECT()
        if not u.GetWindowRect(kid,C.byref(pos)): continue
        view=C.c_size_t()
        if not u.SendMessageTimeoutW(kid,0x108f,0,0,2,1000,C.byref(view)): continue
        count=C.c_size_t()
        if not u.SendMessageTimeoutW(kid,0x1004,0,0,2,1000,C.byref(count)): continue
        header=any(u.IsWindowVisible(x) for x in children(kid,"SysHeader32"))
        return dict(address_left=address_left(h),client=rect.bottom,list_bottom=pos.bottom-origin.y,view=view.value,width=rect.right,items=count.value,header=header)
exe=Path(sys.argv[2]).resolve()
profile=Path(sys.argv[1]).resolve()
env=dict(os.environ,APPDATA=str(profile),LOCALAPPDATA=str(profile.parent/"Local"))
records=[]
for run,target in enumerate(sys.argv[3:],1):
    test=Path(target)
    expected=len(list(test.iterdir()))
    # An elevated GitHub runner would otherwise forward to a different PID
    # and user profile. This is the normal argument of WinRust's session child.
    ps=subprocess.Popen([str(exe),str(test),"--new-window","--wr-session-child"],env=env)
    h=None
    try:
        for _ in range(150):
            time.sleep(.1)
            h=getmain(ps.pid)
            if h:break
            assert ps.poll() is None,ps.returncode
        assert h,"RustExplorer did not open"
        assert u.GetPropW(h,"WinRust.Minimal.Window"),"missing Minimal identifier"
        dpi=u.GetDpiForWindow(h)
        sc=lambda v: int(v*dpi/96+.5)
        x=sc(12)+3*(sc(36)+sc(4))+sc(36)+sc(8)+sc(40)
        for width in (1140,720):
            assert u.SetWindowPos(h,None,0,0,width,560,0x16)
            found=None
            for _ in range(48):
                time.sleep(.1)
                found=inspect(h)
                if (found and found["address_left"]==x and found["client"]>200 and found["list_bottom"]==found["client"]
                     and found["view"]==2 and found["items"]==expected and not found["header"]):break
            print("window",run, width,found,"target count",expected,flush=True)
            assert found and found['client']>200 and found['list_bottom']==found['client'],found
            assert found['view']==2 and not found['header'],found
            assert found['items']==expected,found
            assert found['address_left']==x,(found,x)
            records.append(dict(run=run,**found))
    finally:
        if h:u.PostMessageW(h,16,0,0)
        try:ps.wait(6)
        except subprocess.TimeoutExpired:ps.terminate();ps.wait(5)
    assert ps.returncode==0,ps.returncode
out=Path("../dist/test.json")
data=json.loads(out.read_text()) if out.exists() else {}
data[os.environ["TEST_CASE"]]=dict(runs=records,sha256=hashlib.sha256(exe.read_bytes()).hexdigest())
out.write_text(json.dumps(data,indent=2))

