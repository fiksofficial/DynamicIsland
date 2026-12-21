//! Explorer file drops. Only copy/link effects are allowed. No operation deletes the original file.
use super::graphics;
use std::{
    cell::Cell,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::DeleteObject,
        System::{Com::*, Ole::*, SystemServices::MODIFIERKEYS_FLAGS},
        UI::Shell::*,
    },
    core::{HSTRING, Ref, Result, implement, w},
};

// SHDoDragDrop pumps messages and can call this very window's IDropTarget.
thread_local! { static DRAGGING_OUT: Cell<bool> = const { Cell::new(false) }; }

pub enum DropEvent {
    Hover(bool),
    Files(Vec<PathBuf>),
}

fn format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}
pub fn paths(data: &IDataObject) -> Result<Vec<PathBuf>> {
    unsafe {
        let mut medium = data.GetData(&format())?;
        let mut paths = Vec::new();
        if medium.tymed == TYMED_HGLOBAL.0 as u32 {
            let files = HDROP(medium.u.hGlobal.0);
            let n = DragQueryFileW(files, u32::MAX, None).min(2048);
            for i in 0..n {
                let len = DragQueryFileW(files, i, None);
                if !(1..=32768).contains(&len) {
                    continue;
                }
                let mut path = vec![0u16; len as usize + 1];
                let actual = DragQueryFileW(files, i, Some(&mut path));
                if actual > 0 && actual <= len {
                    paths.push(OsString::from_wide(&path[..actual as usize]).into());
                }
            }
        }
        ReleaseStgMedium(&mut medium);
        Ok(paths)
    }
}
#[implement(IDropTarget)]
struct Target {
    events: Sender<DropEvent>,
    accept: Cell<bool>,
}

fn effect(allowed: DROPEFFECT, accept: bool) -> DROPEFFECT {
    if !accept {
        DROPEFFECT_NONE
    } else if allowed.0 & DROPEFFECT_COPY.0 != 0 {
        DROPEFFECT_COPY
    } else {
        DROPEFFECT(allowed.0 & DROPEFFECT_LINK.0)
    }
}
#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        let accept = !DRAGGING_OUT.get()
            && data
                .as_ref()
                .is_some_and(|d| unsafe { d.QueryGetData(&format()) }.is_ok());
        self.accept.set(accept);
        unsafe {
            *e = effect(*e, accept);
        }
        let _ = self.events.send(DropEvent::Hover(accept));
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *e = effect(*e, self.accept.get());
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.accept.set(false);
        let _ = self.events.send(DropEvent::Hover(false));
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        let allowed = effect(unsafe { *e }, self.accept.get());
        unsafe {
            *e = DROPEFFECT_NONE;
        }
        let _ = self.DragLeave();
        if allowed != DROPEFFECT_NONE
            && let Some(obj) = data.as_ref()
            && let Ok(files) = paths(obj)
            && !files.is_empty()
            && self.events.send(DropEvent::Files(files)).is_ok()
        {
            unsafe {
                *e = allowed;
            }
        }
        Ok(())
    }
}
pub struct Registration(HWND);
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(self.0);
        }
    }
}
pub fn register(hwnd: HWND, events: Sender<DropEvent>) -> Result<Registration> {
    let target: IDropTarget = Target {
        events,
        accept: Cell::new(false),
    }
    .into();
    unsafe {
        RegisterDragDrop(hwnd, &target)?;
    }
    Ok(Registration(hwnd))
}
pub fn choose(hwnd: HWND) -> Result<Vec<PathBuf>> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetTitle(w!("Положить на полку"))?;
        dialog.SetOptions(
            dialog.GetOptions()? | FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST,
        )?;
        dialog.Show(Some(hwnd))?;
        let items = dialog.GetResults()?;
        let mut out = Vec::new();
        for i in 0..items.GetCount()? {
            let p = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = OsString::from_wide(p.as_wide());
            CoTaskMemFree(Some(p.as_ptr().cast()));
            out.push(PathBuf::from(path));
        }
        Ok(out)
    }
}
// The shell parser can reject mixed separators accepted by Rust paths. Keep
// non-Unicode names intact, and avoid the verbatim prefix added by canonicalize.
fn shell_name(path: &Path) -> HSTRING {
    let native: PathBuf = path.components().collect();
    HSTRING::from(native.as_os_str())
}

pub fn object(path: &Path) -> Result<IDataObject> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&shell_name(path), None)?;
        let items: IShellItemArray = SHCreateShellItemArrayFromShellItem(&item)?;
        items.BindToHandler(None, &BHID_DataObject)
    }
}
pub fn drag(hwnd: HWND, path: &Path) -> bool {
    let Ok(data) = object(path) else { return false };
    DRAGGING_OUT.set(true);
    let result =
        unsafe { SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK) };
    DRAGGING_OUT.set(false);
    result.is_ok_and(|effect| effect != DROPEFFECT_NONE)
}
pub fn thumbnail(path: &Path) -> Option<crate::ui::ShelfPicture> {
    use crate::ui::ShelfPicture;
    shell_image(path, 112, SIIGBF_THUMBNAILONLY)
        .and_then(ShelfPicture::photo)
        .or_else(|| shell_image(path, 96, SIIGBF_ICONONLY).map(ShelfPicture::Icon))
}
pub(super) fn channel_icon(pid: u32, name: &str) -> Option<tiny_skia::Pixmap> {
    shell_image(
        &super::system::channel_path(pid, name)?,
        40,
        SIIGBF_ICONONLY,
    )
}
fn shell_image(path: &Path, size: i32, flags: SIIGBF) -> Option<tiny_skia::Pixmap> {
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&shell_name(path), None).ok()?;
        let bitmap = item.GetImage(SIZE { cx: size, cy: size }, flags).ok()?;
        let picture = graphics::shell_bitmap(bitmap);
        let _ = DeleteObject(bitmap.into());
        picture
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_never_requests_a_move() {
        assert_eq!(effect(DROPEFFECT_MOVE, true), DROPEFFECT_NONE);
        assert_eq!(
            effect(DROPEFFECT_MOVE | DROPEFFECT_LINK, true),
            DROPEFFECT_LINK
        );
        assert_eq!(
            effect(DROPEFFECT_COPY | DROPEFFECT_MOVE, true),
            DROPEFFECT_COPY
        );
        assert_eq!(effect(DROPEFFECT_COPY, false), DROPEFFECT_NONE);
    }

    #[test]
    fn mixer_rejects_a_recycled_pid_and_loads_the_actual_process_icon() {
        let _apt = super::super::Apartment::mta().unwrap();
        let exe = std::env::current_exe().unwrap();
        let pid = std::process::id();
        assert!(channel_icon(pid, "closed-player").is_none());
        let picture = channel_icon(pid, exe.file_stem().unwrap().to_str().unwrap()).unwrap();
        assert!(picture.pixels().iter().any(|p| p.alpha() > 128));
    }
    #[test]
    fn documents_without_a_photo_use_the_shell_icon() {
        let _apt = super::super::Apartment::mta().unwrap();
        let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let Some(crate::ui::ShelfPicture::Icon(img)) = thumbnail(&file) else {
            panic!("missing document icon")
        };
        assert!(img.pixels().iter().any(|p| p.alpha() > 128));
    }
    #[test]
    fn shell_roundtrip_and_return_to_same_shelf() {
        unsafe {
            OleInitialize(None).unwrap();
        }
        let _ole = super::super::Ole;
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/windows/fixtures/qr.png");
        let data = object(&path).unwrap();
        assert_eq!(paths(&data).unwrap(), [path]);
        let (events, rx) = std::sync::mpsc::channel();
        let target: IDropTarget = Target {
            events,
            accept: Cell::new(false),
        }
        .into();
        for own in [true, false] {
            DRAGGING_OUT.set(own);
            let mut effect = DROPEFFECT_COPY;
            unsafe {
                target
                    .DragEnter(&data, MODIFIERKEYS_FLAGS(0), POINTL::default(), &mut effect)
                    .unwrap();
                target.DragLeave().unwrap();
            }
            assert_eq!(
                effect,
                if own {
                    DROPEFFECT_NONE
                } else {
                    DROPEFFECT_COPY
                }
            );
            assert!(matches!(rx.try_recv(), Ok(DropEvent::Hover(v)) if v!=own));
            assert!(matches!(rx.try_recv(), Ok(DropEvent::Hover(false))));
        }
    }
}
