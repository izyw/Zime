//! C ABI 契约测试：需要 `ZIME_ENGINE_DATA`（或工作区 engine-data）可打开。
//! 未找到数据时跳过，保证离线构建也能跑单测。

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::PathBuf;

use zime_engine_ffi::*;

fn data_dir() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ZIME_ENGINE_DATA") {
        if !p.trim().is_empty() {
            return Some(PathBuf::from(p));
        }
    }
    let guess = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../engine-data");
    if guess.join("manifest.bin").is_file() {
        Some(guess)
    } else {
        None
    }
}

unsafe fn s(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

unsafe fn open() -> Option<*mut ZimeEngine> {
    let Some(dir) = data_dir() else {
        eprintln!("跳过 FFI 测试：未找到 engine-data");
        return None;
    };
    let cdir = CString::new(dir.to_string_lossy().as_bytes()).unwrap();
    let mut err = [0 as c_char; 256];
    let e = zime_engine_open(cdir.as_ptr(), err.as_mut_ptr(), err.len());
    assert!(!e.is_null(), "打开数据失败: {}", s(err.as_ptr()));
    Some(e)
}

#[test]
fn abi_and_version() {
    assert_eq!(zime_engine_abi_version(), 1);
    let v = unsafe { s(zime_engine_version()) };
    assert!(!v.is_empty());
}

#[test]
fn open_text_candidates_and_commit() {
    let Some(engine) = (unsafe { open() }) else { return };
    unsafe {
        let mut err = [0 as c_char; 256];
        let session = zime_session_new(engine, std::ptr::null(), std::ptr::null(), err.as_mut_ptr(), err.len());
        assert!(!session.is_null(), "创建会话失败: {}", s(err.as_ptr()));
        assert_eq!(zime_session_is_composing(session), 0);

        let nihao = CString::new("nihao").unwrap();
        let step = zime_session_text(session, nihao.as_ptr());
        assert!(!step.is_null());
        assert!(zime_step_error(step).is_null());
        assert_eq!(s(zime_step_preedit_raw(step)), "nihao");
        assert!(zime_step_candidate_count(step) >= 1);
        let first = s(zime_step_candidate_text(step, 0));
        assert_eq!(first, "你好");
        assert_eq!(zime_step_candidate_start(step, 0), 0);
        assert!(zime_step_candidate_end(step, 0) >= 2);
        assert_eq!(zime_session_is_composing(session), 1);

        let commit = zime_session_select(session, 0);
        assert!(!commit.is_null());
        let mut committed = String::new();
        for i in 0..zime_step_effect_count(commit) {
            if zime_step_effect_kind(commit, i as usize) == 1 {
                committed = s(zime_step_effect_text(commit, i as usize));
            }
        }
        assert_eq!(committed, "你好");
        assert_eq!(zime_session_is_composing(session), 0);
        zime_step_free(commit);

        let exported = zime_session_export_user_tsv(session);
        assert!(!exported.is_null());
        zime_string_free(exported);
        zime_step_free(step);
        zime_session_free(session);
        zime_engine_free(engine);
    }
}

#[test]
fn options_time_context_and_layers() {
    let Some(engine) = (unsafe { open() }) else { return };
    unsafe {
        let mut err = [0 as c_char; 256];
        let mut opts = zime_session_options_default();
        assert_eq!(opts.page_size, 7);
        opts.page_size = 5;
        let session = zime_session_new(engine, std::ptr::null(), &opts, err.as_mut_ptr(), err.len());
        assert!(!session.is_null(), "{}", s(err.as_ptr()));
        assert_eq!(zime_session_set_option(session, CString::new("page_size").unwrap().as_ptr(), 5, err.as_mut_ptr(), err.len()), 0);
        assert_ne!(zime_session_set_option(session, CString::new("nope").unwrap().as_ptr(), 0, err.as_mut_ptr(), err.len()), 0);

        let time = ZimeCivilTime {
            year: 2027, month: 1, day: 1, hour: 12, minute: 0, second: 0, weekday: 5, has_now: 1,
            reserved: [0], utc_offset_minutes: 480,
        };
        assert_eq!(zime_session_set_time(session, &time), 0);
        let ctx = CString::new("今天").unwrap();
        assert_eq!(zime_session_set_context_text(session, ctx.as_ptr()), 0);

        let text = CString::new("nihao").unwrap();
        let step = zime_session_text(session, text.as_ptr());
        assert!(!step.is_null());
        assert_eq!(zime_step_page_size(step), 5);
        assert!(zime_step_candidate_count(step) <= 5);
        zime_step_free(step);
        zime_session_free(session);

        let dir = data_dir().unwrap();
        let cdir = CString::new(dir.to_string_lossy().as_bytes()).unwrap();
        let extras = [cdir.as_ptr()];
        let layered = zime_engine_open_layered(cdir.as_ptr(), extras.as_ptr(), 1, 0, err.as_mut_ptr(), err.len());
        assert!(!layered.is_null(), "{}", s(err.as_ptr()));
        zime_engine_free(layered);
        zime_engine_free(engine);
    }
}
