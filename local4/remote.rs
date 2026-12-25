// Anonymous public releases. No token, command line client or address from
// the response is ever used to choose the download destination.
use super::{hash,http,image_valid,version,R};
use serde_json::Value as JsonObject;
const NAME:&str="Shadow1816/WinRust-Minimal";
const UP:&str="HuhDept/WinRust";
const BAD:&str="Не удалось подтвердить подлинность выпуска Minimal. Установленная копия сохранена.";
const OWNER:u64=346889841;
const BOT:u64=41898282;
const MAX:usize=64<<20;

fn require(v:bool)->R<()> {if v{Ok(())}else{Err(BAD.into())}}
fn hex(s:&str,n:usize)->bool{s.len()==n && s.bytes().all(|c|c.is_ascii_hexdigit()&&!c.is_ascii_uppercase())}
fn obj(o:&JsonObject,k:&str)->R<JsonObject>{o.get(k).filter(|v|v.is_object()).cloned().ok_or_else(||BAD.to_owned())}
fn val(o:&JsonObject,k:&str)->R<String>{o.get(k).and_then(|v|v.as_str()).map(str::to_owned).ok_or_else(||BAD.to_owned())}
fn num(o:&JsonObject,k:&str)->R<u64>{o.get(k).and_then(|v|v.as_u64()).filter(|&n|n>0).ok_or_else(||BAD.to_owned())}
fn flag(o:&JsonObject,k:&str)->R<bool>{o.get(k).and_then(|v|v.as_bool()).ok_or_else(||BAD.to_owned())}
fn parse(s:&str)->R<JsonObject>{serde_json::from_str(s).map_err(|_|BAD.to_owned())}
fn json(repo:&str,route:&str)->R<Option<JsonObject>>{
    let Some(b)=http::get(&format!("https://api.github.com/repos/{repo}/{route}"),2<<20)? else{return Ok(None)};
    parse(std::str::from_utf8(&b).map_err(|_|BAD)?).map(Some)
}
fn fetch(repo:&str,route:&str)->R<JsonObject>{json(repo,route)?.ok_or_else(||BAD.to_owned())}
fn published(o:&JsonObject,repo:&str,tag:&str)->R<()>{
    require(val(o,"tag_name")?==tag && !flag(o,"draft")? && !flag(o,"prerelease")?
        && !val(o,"published_at")?.is_empty() && val(o,"html_url")?==format!("https://github.com/{repo}/releases/tag/{tag}"))
}
fn is_bot(o:&JsonObject)->R<()>{
    require(num(o,"id")?==BOT && val(o,"login")?=="github-actions[bot]" && val(o,"type")?=="Bot")
}
fn origin(tag:&str)->R<String>{
    require(version(tag).is_some())?;
    published(&fetch(UP,&format!("releases/tags/{tag}"))?,UP,tag)?;
    let link=fetch(UP,&format!("git/ref/tags/{tag}"))?;
    require(val(&link,"ref")?==format!("refs/tags/{tag}"))?;
    let mut target=obj(&link,"object")?;
    for _ in 0..8{
        let sha=val(&target,"sha")?;
        require(hex(&sha,40))?;
        match val(&target,"type")?.as_str(){
            "commit"=>return Ok(sha),
            "tag"=>{
                let inner=fetch(UP,&format!("git/tags/{sha}"))?;
                require(val(&inner,"sha")?==sha)?;
                target=obj(&inner,"object")?;
            }
            _=>return Err(BAD.into())
        }
    }
    Err(BAD.into())
}
struct Package { recipe:String, source:String, sha:String, run:u64, len:usize, url:String }
fn describe(o:&JsonObject,tag:&str)->R<Package>{
    require(version(tag).is_some())?;
    let label=format!("minimal-{tag}");
    published(o,NAME,&label)?;
    is_bot(&obj(o,"author")?)?;
    let recipe=val(o,"target_commitish")?;
    let manifest=val(o,"body")?;
    let v:Vec<_>=manifest.trim_end_matches(['\n','\r']).split(' ').collect();
    require(hex(&recipe,40) && v.len()==5 && v[0]=="minimal-4" && v[1]==tag && hex(v[2],40) && hex(v[3],64))?;
    let run=v[4].parse::<u64>().map_err(|_|BAD)?;
    require(run!=0 && run.to_string()==v[4])?;
    let file=format!("WinRust-Minimal-{tag}-x64.exe");
    let url=format!("https://github.com/{NAME}/releases/download/{label}/{file}");
    let assets=o.get("assets").and_then(|a|a.as_array()).ok_or(BAD)?;
    require((1..=16).contains(&assets.len()))?;
    let mut len=0;
    for a in assets{
        if val(&a,"name")?!=file{continue}
        is_bot(&obj(&a,"uploader")?)?;
        require(len==0 && val(&a,"state")?=="uploaded" && val(&a,"browser_download_url")?==url
            && val(&a,"digest")?==format!("sha256:{}",v[3]))?;
        len=num(&a,"size")? as usize;
    }
    require((1024..=MAX).contains(&len))?;
    Ok(Package{recipe,source:v[2].to_string(),sha:v[3].to_string(),run,len,url})
}
fn builder(o:&JsonObject,p:&Package)->R<bool>{
    require(num(o,"id")?==p.run && val(o,"head_sha")?==p.recipe && val(o,"head_branch")?=="main"
        && val(o,"path")?==".github/workflows/release.yml"
        && matches!(val(o,"event")?.as_str(),"push"|"schedule"|"workflow_dispatch"))?;
    let mut id=0;
    for key in ["repository","head_repository"] {
        let repo=obj(o,key)?;
        require(val(&repo,"full_name")?==NAME && !flag(&repo,"private")? && num(&obj(&repo,"owner")?,"id")?==OWNER)?;
        let rid=num(&repo,"id")?;
        require(id==0||id==rid)?;
        id=rid;
    }
    if val(o,"status")?!="completed"{return Ok(false)}
    require(val(o,"conclusion")?=="success")?;
    Ok(true)
}
fn verified(p:&Package,b:&[u8])->R<()>{
    require(b.len()==p.len && hash(b)==p.sha && image_valid(b))
}
pub(super) fn obtain(tag:&str)->R<Option<Vec<u8>>>{
    require(version(tag).is_some())?;
    let Some(release)=json(NAME,&format!("releases/tags/minimal-{tag}"))? else{return Ok(None)};
    let package=describe(&release,tag)?;
    let run=fetch(NAME,&format!("actions/runs/{}",package.run))?;
    if !builder(&run,&package)?{return Ok(None)}
    require(origin(tag)?==package.source)?;
    let bytes=http::get(&package.url,package.len)?.ok_or(BAD)?;
    verified(&package,&bytes)?;
    Ok(Some(bytes))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn rejects_wrong_versions_hosts_and_hashes(){
        let data=std::fs::read(std::env::var_os("QA_IMAGE").unwrap()).unwrap();
        let sha=hash(&data);
        let release=r#"{"tag_name":"minimal-v0.8.9","draft":false,"prerelease":false,"published_at":"2026","html_url":"https://github.com/Shadow1816/WinRust-Minimal/releases/tag/minimal-v0.8.9","author":BOT_OBJ,"target_commitish":"RECIPE","body":"minimal-4 v0.8.9 SOURCE HASH 1234","assets":[{"uploader":BOT_OBJ,"state":"uploaded","size":SIZE,"name":"WinRust-Minimal-v0.8.9-x64.exe","browser_download_url":"https://github.com/Shadow1816/WinRust-Minimal/releases/download/minimal-v0.8.9/WinRust-Minimal-v0.8.9-x64.exe","digest":"sha256:HASH"}]}"#
            .replace("BOT_OBJ",r#"{"id":41898282,"login":"github-actions[bot]","type":"Bot"}"#)
            .replace("SOURCE",&"a".repeat(40)).replace("RECIPE",&"b".repeat(40)).replace("HASH",&sha).replace("SIZE",&data.len().to_string());
        let meta=describe(&parse(&release).unwrap(),"v0.8.9").unwrap();
        verified(&meta,&data).unwrap();
        let mut bad=data.clone();bad[500]^=1;assert!(verified(&meta,&bad).is_err());
        for v in [release.replace("41898282","41898281"),release.replace("https://github.com/","https://example.com/"),release.replace("false","true"),release.replace("sha256:","none:"),release.replace("minimal-4","minimal-3")]{
            assert!(describe(&parse(&v).unwrap(),"v0.8.9").is_err())
        }
        let row=r#"{"id":1234,"head_sha":"RECIPE","head_branch":"main","path":".github/workflows/release.yml","event":"schedule","repository":REPO,"head_repository":REPO,"status":"completed","conclusion":"success"}"#
            .replace("RECIPE",&meta.recipe).replace("REPO",r#"{"full_name":"Shadow1816/WinRust-Minimal","private":false,"id":8888,"owner":{"id":346889841}}"#);
        assert!(builder(&parse(&row).unwrap(),&meta).unwrap());
        for v in [row.replace("schedule","pull_request"),row.replace("main","wrong"),row.replace("success","failure"),row.replace("346889841","346889842")]{
            assert!(builder(&parse(&v).unwrap(),&meta).is_err())
        }
    }
    #[test]
    fn winhttp_without_login(){
        assert_eq!(origin("v0.8.9").unwrap(),"6f872c92133b77398afc2f735e8564154928c98b");
        let b=http::get("https://github.com/HuhDept/WinRust/releases/download/v0.8.9/manifest.txt",4096).unwrap().unwrap();
        assert_eq!(hash(&b),"557c99103ea77dcfd56124af01b7547b2ac252c7aaee535806cdc01d5af68bc2");
        assert!(http::get("https://api.github.com/repos/HuhDept/WinRust/releases/tags/v0.0.999999999",1024).unwrap().is_none());
    }
    #[test]
    #[ignore]
    fn verify_published(){
        let bytes=obtain(super::super::TAG).unwrap().expect("public release");
        eprintln!("Verified public Minimal {}",hash(&bytes));
    }
}
