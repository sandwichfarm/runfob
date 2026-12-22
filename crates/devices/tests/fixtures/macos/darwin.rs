// The fake DA objects below never cross into the framework. The completion
// callback does receive a real in-memory DADissenter to exercise its ABI.
use crate::macos::tests::{fixture_read, ready};
use std::cell::RefCell;

#[derive(Default)]
struct State {
    fail: &'static str,
    bsd: String,
    raw: String,
    claim: bool,
    unclaims: usize,
    options: Vec<(char, u32)>,
    releases: usize,
    finished: bool,
    wrote: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn failing(phase: &str) -> bool {
    STATE.with_borrow(|state| state.fail == phase)
}

extern "C" fn session(_: Ref) -> Ref {
    if failing("session") {
        null()
    } else {
        c"session".as_ptr().cast()
    }
}
unsafe extern "C" fn queue(label: *const c_char, attributes: Ref) -> Ref {
    if failing("queue") {
        null()
    } else {
        // SAFETY: the production call site passes a valid static C string and
        // default attributes. No Disk Arbitration objects use this test queue.
        unsafe { dispatch_queue_create(label, attributes) }
    }
}
extern "C" fn schedule(_: Ref, _: Ref) {}
unsafe extern "C" fn create(_: Ref, _: Ref, name: *const c_char) -> Ref {
    // SAFETY: Claim::new passes a live NUL-terminated CString.
    STATE.with_borrow_mut(|s| {
        s.bsd = unsafe { CStr::from_ptr(name) }
            .to_string_lossy()
            .into_owned()
    });
    if failing("disk") {
        null()
    } else {
        c"disk".as_ptr().cast()
    }
}
extern "C" fn copy_media(_: Ref) -> u32 {
    u32::from(!failing("disconnect"))
}
unsafe extern "C" fn registry(_: u32, id: *mut u64) -> i32 {
    // SAFETY: Claim::revalidate supplies the address of a live u64.
    unsafe { *id = 4_294_969_901 + u64::from(failing("replaced")) };
    i32::from(failing("registry"))
}
extern "C" fn release_media(_: u32) -> i32 {
    0
}
extern "C" fn is_claimed(_: Ref) -> u8 {
    u8::from(failing("busy") || (STATE.with_borrow(|s| s.claim) && !failing("lost")))
}
fn finish(cb: Callback, ctx: Ref, status: u32) {
    if status == 0 {
        cb(null(), null(), ctx);
    } else {
        unsafe extern "C" {
            fn DADissenterCreate(allocator: Ref, status: i32, reason: Ref) -> Ref;
        }
        // SAFETY: a newly constructed status value is released after our
        // synchronous callback returns. It has no reference to a device.
        unsafe {
            let error = DADissenterCreate(null(), status as i32, null());
            cb(null(), error, ctx);
            CFRelease(error);
        }
    }
}
const BUSY: u32 = 0xf8da_0002;
extern "C" fn claim(_: Ref, options: u32, _: Option<Release>, _: Ref, cb: Callback, ctx: Ref) {
    if failing("claim-timeout") {
        return;
    }
    let fail = failing("claim");
    STATE.with_borrow_mut(|s| {
        s.options.push(('c', options));
        s.claim = !fail;
    });
    finish(cb, ctx, if fail { BUSY } else { 0 });
}
extern "C" fn unclaim(_: Ref) {
    STATE.with_borrow_mut(|s| {
        s.unclaims += 1;
        s.claim = false;
    });
}
extern "C" fn unmount(_: Ref, options: u32, cb: Callback, ctx: Ref) {
    STATE.with_borrow_mut(|s| s.options.push(('u', options)));
    if failing("unmount-timeout") {
        return;
    }
    let status = if failing("unmount") {
        BUSY
    } else if failing("already") {
        NOT_MOUNTED
    } else {
        0
    };
    finish(cb, ctx, status);
}
extern "C" fn eject(_: Ref, options: u32, cb: Callback, ctx: Ref) {
    STATE.with_borrow_mut(|s| s.options.push(('e', options)));
    if failing("eject-timeout") {
        return;
    }
    finish(cb, ctx, if failing("eject") { BUSY } else { 0 });
}
extern "C" fn release(_: Ref) {
    STATE.with_borrow_mut(|s| s.releases += 1);
}
fn fake_open(path: &str) -> io::Result<File> {
    STATE.with_borrow_mut(|s| s.raw = path.to_owned());
    if failing("open") {
        Err(io::Error::from(io::ErrorKind::WouldBlock))
    } else {
        tempfile::tempfile()
    }
}
fn fake_node(_: &File) -> io::Result<(bool, u64)> {
    Ok((
        !failing("node"),
        (1 << 24) + 27 + u64::from(failing("rdev")),
    ))
}
unsafe fn fake_control(_: &File, request: libc::c_ulong, data: *mut c_void) -> i32 {
    if failing("ioctl") {
        return -1;
    }
    // SAFETY: geometry passes the requested payload type for each code.
    unsafe {
        match request {
            0x4004_6418 => *data.cast::<u32>() = if failing("sector") { 4096 } else { 512 },
            0x4008_6419 => *data.cast::<u64>() = (1 << 26) + u64::from(failing("count")),
            0x4004_641d => *data.cast::<u32>() = u32::from(!failing("writable")),
            0x2000_6416 => {
                assert!(data.is_null());
                STATE.with_borrow_mut(|s| s.finished = true);
                return -i32::from(failing("flush"));
            }
            _ => panic!("unexpected disk ioctl {request:#x}"),
        }
    }
    0
}

fn mock_read(path: &str, args: &[&str]) -> Result<Vec<u8>> {
    let mounted = STATE.with_borrow(|s| !s.options.iter().any(|(op, _)| *op == 'u'));
    fixture_read(path, args, mounted)
}

pub(super) const MOCK: Api = Api {
    claim_timeout: Duration::ZERO,
    action_timeout: Duration::ZERO,
    read: mock_read,
    backing: |path| {
        Ok(if path == Path::new("/source") {
            "disk7s1"
        } else {
            "disk3s1s1"
        }
        .to_owned())
    },
    session,
    queue,
    schedule,
    create,
    copy_media,
    registry,
    release_media,
    is_claimed,
    claim,
    unclaim,
    unmount,
    eject,
    release,
    open: fake_open,
    node: fake_node,
    control: fake_control,
};

#[test]
fn native_claim_raw_handle_and_callback_outcomes() {
    let candidate = ready();
    assert!(discover(&[PathBuf::from("/source")]).unwrap().is_empty());
    assert_eq!(
        discover(&[]).unwrap(),
        std::slice::from_ref(&candidate.device)
    );
    assert!(
        operate(
            &candidate.device,
            &[PathBuf::from("/source")],
            |_| unreachable!()
        )
        .is_err()
    );
    assert!(STATE.with_borrow(|s| s.options.is_empty()));
    for fail in [
        "session",
        "queue",
        "disk",
        "disconnect",
        "registry",
        "replaced",
        "busy",
        "claim",
        "claim-timeout",
        "lost",
        "unmount",
        "unmount-timeout",
        "open",
        "ioctl",
        "node",
        "rdev",
        "sector",
        "count",
        "writable",
        "flush",
        "eject",
        "eject-timeout",
        "already",
        "success",
    ] {
        STATE.set(State {
            fail,
            ..State::default()
        });
        let result = operate(&candidate.device, &[], |f| {
            assert!(f.metadata()?.is_file());
            STATE.with_borrow_mut(|s| {
                assert!(s.claim);
                s.wrote = true;
            });
            Ok(())
        });
        let s = STATE.take();
        assert_eq!(
            s.wrote,
            matches!(
                fail,
                "flush" | "eject" | "eject-timeout" | "already" | "success"
            ),
            "{fail}"
        );
        assert_eq!(s.finished, s.wrote);
        assert_eq!(
            result.is_ok(),
            matches!(fail, "already" | "success"),
            "{fail}"
        );
        assert_eq!(
            s.unclaims,
            usize::from(!matches!(
                fail,
                "session"
                    | "queue"
                    | "disk"
                    | "disconnect"
                    | "registry"
                    | "replaced"
                    | "busy"
                    | "claim"
                    | "claim-timeout"
            ))
        );
        assert!(!s.claim);
        assert_eq!(
            s.releases,
            match fail {
                "session" => 0,
                "disk" | "queue" => 1,
                _ => 2,
            }
        );
        if !s.raw.is_empty() {
            assert_eq!(s.raw, "/dev/rdisk7");
        }
        if !matches!(fail, "session" | "queue") {
            assert_eq!(s.bsd, "disk7");
        }
        if result.is_ok() || fail == "eject" {
            assert_eq!(s.options, [('c', 0), ('u', 1), ('e', 0)]);
        }
        if fail == "eject" {
            assert!(result.unwrap_err().to_string().contains("ejection failed"));
        }
    }
}

#[test]
fn late_completion_cannot_authorize_the_next_request() {
    let mut token = null();
    assert!(response(Duration::ZERO, |_, ctx| token = ctx).is_err());
    let result = response(Duration::ZERO, |cb, ctx| {
        assert_ne!(token, ctx);
        cb(null(), null(), token);
    });
    assert!(result.is_err());
}

#[test]
fn read_only_system_tools_and_regular_file_refusal() {
    assert_eq!(read("/bin/echo", &["ok"]).unwrap(), b"ok\n");
    assert!(read("/usr/bin/false", &[]).is_err());
    assert!(read("/no/such/tool", &[]).is_err());
    assert!(whole(&backing(Path::new("/")).unwrap()).is_some());
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no-such-drive");
    assert!(backing(&missing).is_err());
    assert!(open_raw(missing.to_str().unwrap()).is_err());
    let file = tempfile::tempfile().unwrap();
    assert!(geometry(&SYSTEM, &file).is_err());
    assert!(flush_media(&SYSTEM, &file).is_err());
}
