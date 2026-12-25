// Built directly into the folder manager. No task, service or persistent helper.
mod atomic;
mod remote;
mod http;
mod state;
#[cfg(test)] mod tests;
use state::Install;
use sha2::{Digest,Sha256};
use std::{path::PathBuf,ptr::{null,null_mut},time::Duration,thread};
use windows_sys::Win32::{
    Foundation::{HANDLE,CloseHandle},
    System::Threading::{CreateMutexW,ReleaseMutex,WaitForSingleObject},
    UI::{Shell::SHGetFolderPathW,
        WindowsAndMessaging::MessageBoxW}
};
const TAG:&str=include_str!("version.txt");
#[used]
static KEEP: [u8; 26]=*b"WinRust.Minimal.Embedded.4";
const MARK:&str="WinRust.Minimal.Embedded.4";
type R<T>=Result<T,String>;
fn version(tag:&str)->Option<[u32;3]>{
    let mut fields=tag.strip_prefix('v')?.split('.');
    let mut v=[0;3];
    for n in &mut v{
        let f=fields.next()?;
        if f.is_empty() || f.len()>9 || f.len()>1 && f.starts_with('0') || !f.bytes().all(|c|c.is_ascii_digit()){return None}
        *n=f.parse().ok()?;
    }
    fields.next().is_none().then_some(v)
}
fn hash(data:&[u8])->String{format!("{:x}",Sha256::digest(data))}
fn image_valid(b:&[u8])->bool{
    if b.len()<1024 || b.len()>64<<20 || !b.starts_with(b"MZ"){return false}
    let p=u32::from_le_bytes(b[60..64].try_into().unwrap()) as usize;
    p+96<=b.len() && &b[p..p+6]==b"PE\0\0\x64\x86" && &b[p+24..p+26]==b"\x0b\x02" &&
        &b[p+92..p+94]==b"\x02\0" && [MARK,"WinRust.Minimal.Window","RustExplorer"].iter().all(|s|b.windows(s.len()).any(|x|x==s.as_bytes()))
}
fn w(s:&str)->Vec<u16>{s.encode_utf16().chain([0]).collect()}
fn folder(id:i32)->R<PathBuf>{
    let mut buf=[0u16;260];
    let ret=unsafe{SHGetFolderPathW(null_mut(),id,null_mut(),0,buf.as_mut_ptr())};
    let n=buf.iter().position(|&x|x==0).unwrap_or(0);
    let p=PathBuf::from(String::from_utf16_lossy(&buf[..n]));
    if ret!=0 || !state::dir_ok(&p){return Err("Папка Windows недоступна.".into())}
    Ok(p)
}
fn install()->R<Install>{
    if winrust_common::proc::elevated(){return Err("Запусти Minimal без прав администратора.".into())}
    let p=folder(28)?.join("Programs").join("WinRust Minimal");
    let exe=std::env::current_exe().map_err(|e|e.to_string())?;
    if !state::dir_ok(&p)|| !exe.as_os_str().eq_ignore_ascii_case(p.join(state::LIVE).as_os_str()){
        return Err("Для автообновления открой установленную копию WinRust Minimal из меню «Пуск».".into())
    }
    Ok(Install(p))
}
struct Lock(HANDLE);
impl Lock{
    fn grab(name:&str)->R<Self>{
        let h=unsafe{CreateMutexW(null(),0,w(name).as_ptr())};
        if !h.is_null(){
            if matches!(unsafe{WaitForSingleObject(h,0)},0|128){return Ok(Self(h))}
            unsafe{CloseHandle(h);}
        }
        Err("Идёт другое обновление. Повтори проверку позже.".into())
    }
    fn local()->R<Self>{Self::grab(r"Local\WinRust-Minimal-4-Update")}
    fn stock()->R<Self>{Self::grab(r"Global\WinRust-AutoUpdate")}
}
impl Drop for Lock{fn drop(&mut self){unsafe{ReleaseMutex(self.0);CloseHandle(self.0);}}}
fn ask(msg:&str,flags:u32)->i32{
    unsafe{MessageBoxW(null_mut(),w(msg).as_ptr(),w(&format!("WinRust Minimal 4   ·   {TAG}")).as_ptr(),flags|0x10000)}
}
// false means we have a live request to poll. Drop all locks during the wait.
fn check(app:&Install,manual:bool)->R<(String,bool)>{
    if !manual && !app.auto()?{return Ok((String::new(),true))}
    let pf=folder(38)?;
    let target=state::target(&pf)?;
    let now=app.current()?;
    if version(&target)<=version(&now.tag){
        return Ok((format!("WinRust {target}  ·  Minimal {}. Более нового установленного выпуска нет.",now.tag),true))
    }
    if now.tag!=TAG{return Err("Minimal уже изменился. Открой новое окно для проверки.".into())}
    let Some(exe)=remote::obtain(&target)? else{
        return Ok((format!("Сборка Minimal {target} пока не опубликована. Проверю позже."),false))
    };
    let _stock=Lock::stock()?;
    if state::target(&pf)?!=target || (!manual&&!app.auto()?) {return Err("Во время загрузки версия WinRust изменилась. Проверю позже.".into())}
    app.upgrade(&now,&target,&exe)?;
    Ok((format!("Установлен Minimal {target}. Закрой прежние окна и открой папки заново."),true))
}
fn perform(app:&Install,manual:bool)->R<(String,bool)>{
    let result=check(app,manual);
    match &result {Ok((s,_)) if !s.is_empty()=>app.report(s),Err(s)=>app.report(s),_=>{}}
    result
}
pub(super) fn start(){
    // Only the elected window checks. A sleeping thread is part of the window:
    // it disappears with it, including on a normal exit during a remote build.
    let _=thread::Builder::new().name("Minimal".into()).spawn(||{
        let Ok(app)=install() else{return};
        if app.auto()!=Ok(true){return}
        let _one=loop {
            if let Ok(winner)=Lock::grab(r"Local\WinRust-Minimal-4-Window"){break winner}
            thread::sleep(Duration::from_secs(60));
            if app.auto()!=Ok(true){return}
        };
        loop {
            let delay=if let Ok(_lock)=Lock::local(){
                if app.auto()!=Ok(true){return}
                match perform(&app,false){
                    Ok((_,false))=>1800,
                    Err(_)=>900,
                    _=>3600,
                }
            } else{60};
            thread::sleep(Duration::from_secs(delay));
        }
    });
}
fn menu()->R<String>{
    let app=install()?;
    let _lock=Lock::local()?;
    let installed=app.current()?;
    let on=app.auto()?;
    let last=app.last();
    let heading=format!("Установлен Minimal {}.\n{}\n\n",installed.tag,last);
    if !on{
        match ask(&(heading+"Включить встроенное автообновление?\n\nПосле обновления WinRust программа получит проверенную сборку того же выпуска из открытого репозитория Shadow1816/WinRust-Minimal. Вход не требуется.\n\n«Нет» откроет дополнительные действия."),0x23){
            6=>{
                app.set_auto(true)?;
                start();
                let status=perform(&app,true).map(|p|p.0).unwrap_or_else(|e|e);
                return Ok(format!("Автообновление включено.\n{status}\n\nНастройки открываются по Ctrl+Shift+F12 в окне папки."))
            }
            7=>{},_=>return Ok(String::new())
        }
    }else{
        match ask(&(heading+"Автообновление включено. Проверить сейчас?\n\n«Нет» откроет отключение и откат."),0x23){
            6=>return perform(&app,true).map(|p|p.0),
            7=>{},_=>return Ok(String::new())
        }
    }
    let choice=if on{"Отключить автообновление?"}else{"Проверить обновления один раз?"};
    match ask(&format!("{choice}\n\n«Нет» предложит вернуть предыдущую версию."),0x23){
        6 if on=>{app.set_auto(false)?;Ok("Автообновление отключено.".into())}
        6=>{perform(&app,true).map(|p|p.0)}
        7 if ask("Вернуть предыдущую сборку Minimal и отключить автообновление? Личные настройки сохранятся.",0x124)==6=>{
            let s=app.rollback()?;app.report(&s);Ok(s)
        }
        _=>Ok(String::new())
    }
}
pub(super) fn settings(){
    match menu(){
        Ok(msg) if !msg.is_empty()=>{ask(&msg,0x40);}
        Err(msg)=>{ask(&msg,0x30);}
        _=>{}
    }
}
