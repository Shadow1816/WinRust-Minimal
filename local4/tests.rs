use super::*;
use std::fs;
#[test]
fn releases_and_incomplete_install(){
    assert!(version("v0.10.0")>version("v0.8.9"));
    for s in ["1.0.0","v1.0.x","v1.0.2-beta","v1.02.3","v9.8","v0.8.9\n","v+1.1.1"]{assert!(version(s).is_none());}
    let pf=std::env::temp_dir().join(format!("wr-detect-{}",std::process::id()));
    let p=pf.join("WinRust");fs::create_dir(&pf).unwrap();fs::create_dir(&p).unwrap();
    fs::write(p.join("version.txt"),"\u{feff}v0.10.0\r\n").unwrap();
    assert!(state::target(&pf).is_err());
    fs::write(p.join("plugins.txt"),"v0.8.9").unwrap();assert!(state::target(&pf).is_err());
    fs::write(p.join("plugins.txt"),"v0.10.0").unwrap();assert_eq!(state::target(&pf).unwrap(),"v0.10.0");
    fs::remove_dir_all(&pf).unwrap();
}
#[test]
fn update_restore_and_recover(){
    let root=std::env::temp_dir().join(format!("wr-verify-{}",std::process::id()));
    fs::create_dir(&root).unwrap();
    let exe=fs::read(std::env::var_os("QA_IMAGE").unwrap()).unwrap();
    assert!(image_valid(&exe));
    fs::write(root.join(state::LIVE),&exe).unwrap();
    fs::write(root.join("minimal-4.base"),hash(&exe)).unwrap();
    fs::write(root.join("minimal-4.base.bak"),&exe).unwrap();
    fs::write(root.join("folders.txt"),b"preserve").unwrap();
    let app=Install(root.clone());
    app.set_auto(true).unwrap();
    let old=app.current().unwrap();
    let mut next=exe.clone();next.extend_from_slice(b"Minimal QA v0.9.0");
    assert!(app.upgrade(&old,"v0.8.9",&next).is_err());
    assert!(app.upgrade(&old,"v0.8.8",&next).is_err());
    assert!(app.upgrade(&old,"v0.9.0",&next[..256]).is_err());
    app.upgrade(&old,"v0.9.0",&next).unwrap();
    fs::remove_file(root.join("minimal-4.active")).unwrap();
    let mid=app.current().unwrap();
    assert_eq!(mid.tag,"v0.9.0");
    next.extend_from_slice(b"Minimal QA v0.10.0");
    app.upgrade(&mid,"v0.10.0",&next).unwrap();
    assert_eq!(app.current().unwrap().tag,"v0.10.0");
    assert!(app.auto().unwrap());
    app.rollback().unwrap();
    assert!(!app.auto().unwrap());
    assert_eq!(app.current().unwrap(),mid);
    app.rollback().unwrap();
    assert_eq!(app.current().unwrap(),old);
    assert_eq!(fs::read(root.join("folders.txt")).unwrap(),b"preserve");
    assert!(fs::read(root.join(state::LIVE)).unwrap()==exe);
    fs::remove_dir_all(&root).unwrap();
}
