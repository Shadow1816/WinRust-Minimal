use super::{atomic, hash, image_valid, version};
use std::path::{Path,PathBuf};
use std::{fs,io::Read,os::windows::fs::MetadataExt};
type R<T> = Result<T, String>;
pub(super) const LIVE: &str = "WinRust Minimal.exe";
const LIMIT: usize = 64 << 20;
const ACTIVE: &str = "minimal-4.active";
const PLAN: &str = "minimal-4.plan";
const BASE: &str = "minimal-4.base";
const PREV: &str = "minimal-4.prev";
const FIRST: &str = "v0.8.9";
const PAUSED: &str = "off";

pub(super) fn dir_ok(path:&Path)->bool{
    path.is_absolute() && fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && m.file_attributes()&0x400==0)
}

pub(super) fn read(path:&Path, max:usize)->R<Option<Vec<u8>>> {
    let bad = || format!("Не удалось безопасно прочитать {}", path.display());
    let m = match fs::symlink_metadata(path) {
        Ok(m)=>m,
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(None),
        _=>return Err(bad())
    };
    if !m.is_file() || m.file_attributes() & 0x400 != 0 || m.len()>max as u64 {return Err(bad());}
    let mut b=Vec::new();
    fs::File::open(path).map_err(|_|bad())?.take(max as u64 + 1).read_to_end(&mut b).map_err(|_|bad())?;
    if b.len() as u64 != m.len(){return Err(bad());}
    Ok(Some(b))
}
fn data(p:&Path, n:usize)->R<Vec<u8>> {
    read(p,n)?.ok_or_else(|| format!("Файл не найден\n{}",p.display()))
}
pub(super) fn text(p:&Path)->R<Option<String>> {
    read(p,4096)?.map(|v| String::from_utf8(v).map_err(|_| "Повреждён файл настроек".to_owned())).transpose()
}
fn set_text(p:&Path, s:&str)->R<()> {
    let old=text(p)?;
    if old.as_deref()!=Some(s) {atomic::write(p,old.as_deref().map(str::as_bytes),s.as_bytes())?;}
    Ok(())
}
pub(super) fn target(pf:&Path)->R<String>{
    let p=pf.join("WinRust");
    if !dir_ok(pf)||!dir_ok(&p){return Err("Папка WinRust в Program Files не найдена.".into())}
    let mut tag=String::new();
    for f in ["version.txt","plugins.txt","plugins.txt","version.txt"] {
        let v = data(&p.join(f),512).map_err(|_|format!("Ожидаю завершения установки WinRust. Нет подтверждения в {f}."))?;
        let t=std::str::from_utf8(&v).unwrap_or("").trim_start_matches('\u{feff}').trim();
        if version(t).is_none() || (!tag.is_empty() && t!=tag) {
            return Err("Версии WinRust и его модулей пока не совпадают или имеют неизвестный формат.".into())
        }
        tag=t.to_owned();
    }
    Ok(tag)
}
#[derive(Clone,Debug,Eq,PartialEq)]
pub(super) struct Build {pub(super) tag:String, sha:String}
impl Build{
    fn parse(s:&str)->R<Self>{
        if let Some((t,h))=s.split_once(' ') {
            if version(t).is_some_and(|v|v>=[0,8,9]) && h.len()==64 && h.bytes().all(|x|x.is_ascii_hexdigit() && !x.is_ascii_uppercase()){
                return Ok(Self{tag:t.into(),sha:h.into()})
            }
        }
        Err("Не удалось подтвердить версию Minimal.".into())
    }
    fn line(&self)->String{ format!("{} {}",self.tag,self.sha) }
    fn matches(&self,b:&[u8])->bool{ image_valid(b) && hash(b)==self.sha }
}

pub(super) struct Install(pub(super) PathBuf);
impl Install{
    fn p(&self,name:&str)->PathBuf{self.0.join(name)}
    pub(super) fn auto(&self)->R<bool>{
        match text(&self.p("minimal-4.auto"))?.as_deref(){
            Some("on")=>Ok(true), None|Some(PAUSED)=>Ok(false),
            _=>Err("Повреждена настройка автообновления.".into())
        }
    }
    pub(super) fn set_auto(&self,on:bool)->R<()> {
        self.auto()?;
        set_text(&self.p("minimal-4.auto"),if on{"on"}else{PAUSED})
    }
    pub(super) fn last(&self)->String{
        text(&self.p("minimal-4.last.txt")).ok().flatten().unwrap_or_default()
    }
    pub(super) fn report(&self,msg:&str){
        if msg.len()<=4096 {let _=set_text(&self.p("minimal-4.last.txt"),msg);}
    }
    fn base(&self)->R<Build>{
        let sha=text(&self.p(BASE))?.ok_or("Установи WinRust Minimal 4 через установщик.")?;
        Build::parse(&format!("{FIRST} {sha}"))
    }
    fn copy(&self,name:&str,b:&Build)->R<Vec<u8>>{
        let v=data(&self.p(name),LIMIT)?;
        if !b.matches(&v){return Err("Копия Minimal не прошла проверку. Изменения отменены.".into())}
        Ok(v)
    }
    // If the process ended between replacing the EXE and writing its receipt,
    // the bytes at the live path decide which of the two states survived.
    pub(super) fn current(&self)->R<Build>{
        if !dir_ok(&self.0){return Err("Папка установки Minimal недоступна.".into())}
        let base=self.base()?;
        let current=match text(&self.p(ACTIVE))?{
            Some(line)=>Build::parse(&line)?,None=>base.clone()
        };
        let live=data(&self.p(LIVE),LIMIT)?;
        if current.matches(&live){atomic::clean(&self.0);return Ok(current)}
        if let Some(line)=text(&self.p(PLAN))? {
            if let Some((a,b))=line.split_once('\n') {
                let next=Build::parse(b)?;
                if a==current.line() && next.matches(&live) {
                    set_text(&self.p(ACTIVE),b)?;
                    return Ok(next)
                }
            }
        }
        Err("EXE изменился вне обновления. Minimal оставлен без изменений.".into())
    }
    pub(super) fn upgrade(&self, before:&Build, tag:&str, exe:&[u8])->R<()>{
        if version(tag)<=version(&before.tag)|| !image_valid(exe) {
            return Err("Получена неподходящая версия Minimal.".into())
        }
        let next=Build{tag:tag.to_owned(),sha:hash(exe)};
        if next.sha==before.sha{return Err("Версия изменилась, но получен прежний модуль.".into())}
        self.swap(before,&next,exe,true)
    }
    fn swap(&self, before:&Build,next:&Build,exe:&[u8],save:bool)->R<()>{
        if self.current()?!=*before || !next.matches(exe){return Err("Версия изменилась во время проверки.".into())}
        let live=self.copy(LIVE,before)?;
        let base=self.base()?;
        self.copy("minimal-4.base.bak",&base)?;
        if save {
            let prev=self.p("minimal-4.prev.bak");
            let old=read(&prev,LIMIT)?;
            if let Some(ref bytes)=old{
                let b=text(&self.p(PREV))?.map(|s|Build::parse(&s)).transpose()?;
                if !before.matches(bytes) && !b.is_some_and(|v|v.matches(bytes)) {
                    return Err("Сохранённая копия изменилась. Замена отменена.".into())
                }
            }
            if old.as_ref()!=Some(&live){atomic::write(&prev,old.as_deref(),&live)?;}
            set_text(&self.p(PREV),&before.line())?;
            self.copy("minimal-4.prev.bak",before)?;
        }
        set_text(&self.p(PLAN),&format!("{}\n{}",before.line(),next.line()))?;
        atomic::write(&self.p(LIVE),Some(&live),exe)?;
        if self.current()?!=*next {return Err("Не удалось подтвердить замену Minimal.".into())}
        Ok(())
    }
    pub(super) fn rollback(&self)->R<String>{
        let now=self.current()?;
        let prev=text(&self.p(PREV))?.map(|s|Build::parse(&s)).transpose()?;
        let (b,name)=match prev{
            Some(v) if version(&v.tag)<version(&now.tag)=>(v,"minimal-4.prev.bak"),
            _=>(self.base()?,"minimal-4.base.bak")
        };
        if version(&b.tag)>=version(&now.tag){return Err("Нет предыдущего обновления для отката.".into())}
        let exe=self.copy(name,&b)?;
        self.set_auto(false)?;
        self.swap(&now,&b,&exe,false)?;
        Ok(format!("Восстановлен Minimal {}. Автообновление отключено. Заново открой окна папок.",b.tag))
    }
}
