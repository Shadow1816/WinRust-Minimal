// Fixed filenames and the update mutex belong to the caller. A running image
// is renamed aside on systems that do not support replacing an active image.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    mem::{offset_of, size_of},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path},
    sync::atomic::{AtomicU64, Ordering},
};
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileW, SetFileInformationByHandle, FileDispositionInfo, FileRenameInfoEx,
    FILE_DISPOSITION_INFO, FILE_RENAME_INFO, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_DELETE,
};

const LIMIT: usize = 64 << 20;
const DELETE_ACCESS: u32 = 0x10000;
const REPLACE_IF_EXISTS: u32 = 1;
const POSIX_SEMANTICS: u32 = 2;

fn invalid() -> io::Error {
    io::Error::other("Файл изменился или путь установки небезопасен")
}

fn verify(f: &mut File, expected: &[u8]) -> io::Result<()> {
    let m = f.metadata()?;
    if !m.is_file() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || m.len() != expected.len() as u64
    {
        return Err(invalid());
    }
    f.rewind()?;
    let mut buffer = [0u8; 32768];
    for part in expected.chunks(buffer.len()) {
        f.read_exact(&mut buffer[..part.len()])?;
        if &buffer[..part.len()] != part {
            return Err(invalid());
        }
    }
    Ok(())
}

fn stage(dir: &Path) -> io::Result<File> {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    for _ in 0..64 {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let name = format!(".minimal-{}-{n}.tmp", std::process::id());
        let r = OpenOptions::new()
            .read(true).write(true).create_new(true)
            .access_mode(0xc0000000 | DELETE_ACCESS) // GENERIC_READ | GENERIC_WRITE
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ)
            .open(dir.join(name));
        match r {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            result => return result,
        }
    }
    Err(io::Error::other("Не удалось создать временный файл Minimal"))
}

fn publish(staged: &File, path: &Path, replace: bool) -> io::Result<()> {
    let name: Vec<u16> = path.as_os_str().encode_wide().collect();
    if name.len() > 32767 || name.contains(&0) {
        return Err(invalid());
    }
    // Allocate pointer-aligned storage including the variable-length WCHAR
    // tail. RootDirectory stays NULL as path is always absolute.
    let bytes = size_of::<FILE_RENAME_INFO>() + name.len() * 2;
    let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let ptr = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    unsafe {
        // The anonymous union's Flags field occupies the first DWORD.
        ptr.cast::<u32>().write(if replace { REPLACE_IF_EXISTS | POSIX_SEMANTICS } else { 0 });
        (*ptr).FileNameLength = (name.len() * 2) as u32;
        let dst = ptr.cast::<u8>().add(offset_of!(FILE_RENAME_INFO, FileName)).cast::<u16>();
        std::ptr::copy_nonoverlapping(name.as_ptr(), dst, name.len());
        if SetFileInformationByHandle(staged.as_raw_handle(), FileRenameInfoEx,
            ptr.cast(), bytes as u32) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

// Exactly like the upstream WinRust swap, but do not clobber a name that
// another process has created. The saved plan lets setup recover a power cut.
fn move_new(from:&Path,to:&Path)->io::Result<()>{
    let wide=|p:&Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    if unsafe{MoveFileW(wide(from).as_ptr(),wide(to).as_ptr())}==0{
        return Err(io::Error::last_os_error())
    }
    Ok(())
}
fn aside(path:&Path,bytes:&[u8])->std::path::PathBuf{
    path.with_file_name(format!("minimal-4.running-{}.bak",super::hash(bytes)))
}
pub(super) fn clean(dir:&Path) {
    // Do not touch names with unknown contents or links. A mapped image may
    // be locked until the last folder window exits.
    if let Ok(entries)=fs::read_dir(dir) {
        for entry in entries.flatten().take(100) {
            let path=entry.path();
            let name=entry.file_name();
            let Some(name)=name.to_str() else{continue};
            let Some(id)=name.strip_prefix("minimal-4.running-").and_then(|s|s.strip_suffix(".bak")) else{continue};
            if id.len()!=64 || !id.bytes().all(|c|c.is_ascii_hexdigit()){continue}
            if let Ok(Some(bytes))=super::state::read(&path,LIMIT) {
                if super::image_valid(&bytes) && super::hash(&bytes)==id {let _=fs::remove_file(&path);}
            }
        }
    }
}
fn swap_image(path:&Path,old:&[u8],stage:&File)->io::Result<()>{
    let prior=aside(path,old);
    move_new(path,&prior)?;
    let commit=(|| {
        let mut f=File::open(&prior)?;
        verify(&mut f,old)?;
        publish(stage,path,false)
    })();
    if let Err(e)=commit{
        if move_new(&prior,path).is_err(){
            return Err(io::Error::other("Запусти установщик Minimal для восстановления файла из копии."))
        }
        return Err(e);
    }
    let _=fs::remove_file(&prior);
    Ok(())
}

fn replace(path: &Path, old: Option<&[u8]>, new: &[u8]) -> io::Result<()> {
    if !path.is_absolute() || path.file_name().is_none()
        || path.components().any(|c| matches!(c, Component::ParentDir))
        || new.len() > LIMIT || old.is_some_and(|b| b.len() > LIMIT)
    {
        return Err(invalid());
    }
    let dir = path.parent().ok_or_else(invalid)?;
    for ancestor in dir.ancestors() {
        let m = fs::symlink_metadata(ancestor)?;
        if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid());
        }
    }
    let mut stage = stage(dir)?;
    let result = (|| {
        stage.write_all(new)?;
        stage.sync_all()?;
        verify(&mut stage, new)?;
        if let Some(bytes) = old {
            // Keep the checked target open without write sharing until the
            // rename. The old mapping lives until its last user exits.
            let mut held = OpenOptions::new().read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
            verify(&mut held, bytes)?;
            let primary=publish(&stage, path, true);
            drop(held);
            if primary.is_err() && path.file_name().is_some_and(|p|p==super::state::LIVE){
                return swap_image(path,bytes,&stage)
            }
            primary
        } else {
            // No REPLACE flag, so even a racing creation is left intact.
            publish(&stage, path, false)
        }
    })();
    if result.is_err() {
        // Discard only the still-open temporary file, never a pathname that
        // another process could have reused. No delete/rename-away fallback.
        unsafe {
            let yes: u32 = 1;
            let _ = SetFileInformationByHandle(stage.as_raw_handle(), FileDispositionInfo,
                (&yes as *const u32).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32);
        }
    }
    drop(stage);
    result
}

pub(super) fn write(path: &Path, old: Option<&[u8]>, new: &[u8]) -> Result<(), String> {
    replace(path, old, new).map_err(|e| format!("Не удалось записать {}. {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Command};

    const SUFFIX: &[u8] = b"WinRust Minimal test PE overlay";
    const CHILD: &str = "WINRUST_MINIMAL_ATOMIC_CHILD";

    #[test]
    fn running_image_child() {
        let Some(file) = env::var_os(CHILD) else { return };
        let exe = env::current_exe().unwrap();
        assert_eq!(exe, std::path::PathBuf::from(file));
        assert!(exe.starts_with(env::temp_dir()));
        assert_eq!(exe.file_name().unwrap(), super::super::state::LIVE);
        let before = fs::read(&exe).unwrap();
        let mut after = before.clone();
        after.extend_from_slice(SUFFIX);
        write(&exe, Some(&before), &after).unwrap();
        assert!(fs::read(&exe).unwrap() == after);
    }

    #[test]
    fn replace_running_image_and_relaunch() {
        let dir = env::temp_dir().join(format!("minimal-exe-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let exe = dir.join(super::super::state::LIVE);
        let original = fs::read(env::current_exe().unwrap()).unwrap();
        write(&exe, None, &original).unwrap();
        assert!(write(&exe, None, b"collision").is_err());
        assert!(write(&exe, Some(b"stale"), b"invalid").is_err());
        assert!(fs::read(&exe).unwrap() == original);
        let child = Command::new(&exe)
            .args(["atomic::tests::running_image_child", "--test-threads=1", "--nocapture"])
            .env(CHILD, &exe).output().unwrap();
        assert!(child.status.success(), "{} {}", String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr));
        let next = fs::read(&exe).unwrap();
        assert_eq!(next.len(), original.len() + SUFFIX.len());
        assert!(next.starts_with(&original) && next.ends_with(SUFFIX));
        let again = Command::new(&exe).arg("--list").env_remove(CHILD).output().unwrap();
        assert!(again.status.success());
        write(&exe, Some(&next), &original).unwrap();
        assert!(fs::read(&exe).unwrap() == original);
        let moved=aside(&exe,&original);
        if moved.exists() {
            assert!(fs::read(&moved).unwrap()==original);
            fs::remove_file(moved).unwrap();
        }
        fs::remove_file(exe).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
