use std::{
    cell::RefCell,
    fs::OpenOptions,
    io::{self, Write as _},
    mem,
    os::unix::fs::OpenOptionsExt as _,
    path::PathBuf,
    sync::Arc,
};

use ashpd::documents::file_transfer::{FileTransfer, StartTransferOptions};
use filedescriptor::FileDescriptor;
use futures::{FutureExt as _, future::Shared};
use gpui::{BackgroundExecutor, ExternalDragPayload, Task};
use gpui_util::ResultExt as _;
use wayland_client::{
    Proxy as _,
    protocol::{
        wl_data_device::WlDataDevice,
        wl_data_source::{Event, WlDataSource},
        wl_surface::WlSurface,
    },
};

const MIME_TYPE: &str = "application/vnd.portal.filetransfer";
const MAX_FILES_PER_MESSAGE: usize = 16;

pub(super) struct FileTransfers {
    executor: BackgroundExecutor,
    portal: Shared<Task<Option<Arc<FileTransfer>>>>,
    active: RefCell<Vec<ActiveTransfer>>,
}

struct ActiveTransfer {
    source: WlDataSource,
    portal: Arc<FileTransfer>,
    paths: Vec<PathBuf>,
    key: Option<Shared<Task<Option<String>>>>,
}

pub(super) struct FileDragDevice<'a> {
    device: &'a WlDataDevice,
    payload: &'a ExternalDragPayload,
    transfers: &'a FileTransfers,
}

impl FileTransfers {
    pub(super) fn new(executor: BackgroundExecutor) -> Self {
        let portal = executor.spawn(async {
            find_portal()
                .await
                .inspect_err(|error| log::debug!("no portal for dragged files: {error}"))
                .ok()
        });
        Self {
            executor,
            portal: portal.shared(),
            active: RefCell::default(),
        }
    }

    pub(super) fn drag_device<'a>(
        &'a self,
        device: &'a WlDataDevice,
        payload: &'a ExternalDragPayload,
    ) -> FileDragDevice<'a> {
        FileDragDevice {
            device,
            payload,
            transfers: self,
        }
    }

    pub(super) fn handle(&self, source: &WlDataSource, event: Event) -> Option<Event> {
        let mut active = self.active.borrow_mut();
        let Some(index) = active
            .iter()
            .position(|transfer| transfer.source == *source)
        else {
            return Some(event);
        };
        match event {
            Event::Send { mime_type, fd } if mime_type == MIME_TYPE => {
                let transfer = &mut active[index];
                let key = transfer.key.get_or_insert_with(|| {
                    let portal = transfer.portal.clone();
                    let paths = mem::take(&mut transfer.paths);
                    let key = async move { start_transfer(&portal, paths).await.log_err() };
                    self.executor.spawn(key).shared()
                });
                let key = key.clone();
                self.executor
                    .spawn(async move {
                        if let Some(key) = key.await {
                            let mut receiver = FileDescriptor::new(fd);
                            receiver.set_non_blocking(true).log_err();
                            receiver.write_all(key.as_bytes()).log_err();
                        }
                    })
                    .detach();
                None
            }
            Event::DndFinished | Event::Cancelled => {
                let transfer = active.swap_remove(index);
                if let Some(key) = transfer.key {
                    self.executor
                        .spawn(async move {
                            if let Some(key) = key.await {
                                transfer.portal.stop_transfer(&key).await.log_err();
                            }
                        })
                        .detach();
                }
                Some(event)
            }
            _ => Some(event),
        }
    }

    fn offer(&self, source: &WlDataSource, payload: &ExternalDragPayload) {
        #[allow(irrefutable_let_patterns)]
        let ExternalDragPayload::Files(files) = payload else {
            return;
        };
        let Some(portal) = self.portal.clone().now_or_never().flatten() else {
            return;
        };
        let files = files.entries();
        if files.iter().any(|(_, is_directory)| *is_directory) {
            return;
        }

        source.offer(MIME_TYPE.to_owned());
        let mut active = self.active.borrow_mut();
        active.retain(|transfer| transfer.source.is_alive());
        active.push(ActiveTransfer {
            source: source.clone(),
            portal,
            paths: files.iter().map(|(path, _)| path.clone()).collect(),
            key: None,
        });
    }
}

impl FileDragDevice<'_> {
    pub(super) fn start_drag(
        &self,
        source: Option<&WlDataSource>,
        origin: &WlSurface,
        icon: Option<&WlSurface>,
        serial: u32,
    ) {
        if let Some(source) = source {
            self.transfers.offer(source, self.payload);
        }
        self.device.start_drag(source, origin, icon, serial);
    }
}

async fn find_portal() -> ashpd::Result<Arc<FileTransfer>> {
    let portal = FileTransfer::new().await?;
    portal.get_property::<u32>("version").await?;
    Ok(Arc::new(portal))
}

async fn start_transfer(portal: &FileTransfer, paths: Vec<PathBuf>) -> anyhow::Result<String> {
    let mut path_only = OpenOptions::new();
    path_only.read(true).custom_flags(libc::O_PATH);
    let files = paths.iter().map(|path| path_only.open(path));
    let files = files.collect::<io::Result<Vec<_>>>()?;

    let options = StartTransferOptions::default()
        .set_writable(false)
        .set_auto_stop(false);
    let key = portal.start_transfer(options).await?;
    for files in files.chunks(MAX_FILES_PER_MESSAGE) {
        if let Err(error) = portal.add_files(&key, files, Default::default()).await {
            portal.stop_transfer(&key).await.log_err();
            return Err(error.into());
        }
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use std::{
        any::Any,
        cell::RefCell,
        collections::HashMap,
        env,
        ffi::CString,
        fs::{self, File},
        io::{self, Read as _},
        mem,
        os::{
            fd::{AsRawFd as _, OwnedFd},
            unix::{fs::MetadataExt as _, net::UnixStream},
        },
        path::PathBuf,
        rc::Rc,
        sync::{Arc, Mutex, mpsc},
        thread,
        time::{Duration, Instant},
    };

    use ashpd::zbus;
    use async_io::{Async, block_on};
    use gpui::{
        Bounds, Empty, ExternalDragPayload, FileDragPaths, GraphicalEnvironment, PlatformWindow,
        Point, WindowBounds, WindowHandle, WindowKind, WindowParams, px, size,
    };
    use wayland_backend::{
        message,
        protocol::{Argument, Message},
        rs::server::{
            Backend, ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
        },
    };
    use wayland_client::{
        Proxy as _,
        protocol::{
            wl_compositor::WlCompositor, wl_data_device_manager::WlDataDeviceManager,
            wl_data_source, wl_output::WlOutput, wl_seat::WlSeat, wl_shm,
        },
    };
    use wayland_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase;

    use crate::linux::{LinuxCommon, wayland::client::WaylandConnection};

    const KEY: &str = "application/vnd.portal.filetransfer";
    const PATHS: &str = "text/uri-list";
    const PRIVATE_BUS: &str = "GPUI_TEST_PRIVATE_BUS";
    const TIMEOUT: Duration = Duration::from_secs(15);

    struct Compositor {
        offers: Mutex<Vec<String>>,
        drags: mpsc::Sender<(ObjectId, Vec<String>)>,
    }

    impl ClientData for Compositor {}

    impl GlobalHandler<()> for Compositor {
        fn bind(
            self: Arc<Self>,
            handle: &Handle,
            _: &mut (),
            _: ClientId,
            _: GlobalId,
            object: ObjectId,
        ) -> Arc<dyn ObjectData<()>> {
            if object.interface().name == wl_shm::WlShm::interface().name {
                for format in [wl_shm::Format::Argb8888, wl_shm::Format::Xrgb8888] {
                    let format = Argument::Uint(format.into());
                    let event = message!(object.clone(), wl_shm::EVT_FORMAT_OPCODE, [format]);
                    handle.send_event(event).unwrap();
                }
            }
            self
        }
    }

    impl ObjectData<()> for Compositor {
        fn request(
            self: Arc<Self>,
            _: &Handle,
            _: &mut (),
            _: ClientId,
            request: Message<ObjectId, OwnedFd>,
        ) -> Option<Arc<dyn ObjectData<()>>> {
            let requests = request.sender_id.interface().requests;
            let mut offers = self.offers.lock().unwrap();
            match (requests[usize::from(request.opcode)].name, &*request.args) {
                ("offer", [Argument::Str(Some(mime_type))]) => {
                    offers.push(mime_type.to_str().unwrap().to_owned());
                }
                ("start_drag", [Argument::Object(source), ..]) => {
                    let drag = (source.clone(), mem::take(&mut *offers));
                    self.drags.send(drag).unwrap();
                }
                _ => {}
            }
            drop(offers);
            let mut arguments = request.args.iter();
            let creates_object = arguments.any(|argument| matches!(argument, Argument::NewId(_)));
            creates_object.then_some(self as _)
        }

        fn destroyed(self: Arc<Self>, _: &Handle, _: &mut (), _: ClientId, _: ObjectId) {}
    }

    async fn serve(mut compositor: Backend<()>) -> io::Result<()> {
        let requests = Async::new(compositor.poll_fd().try_clone_to_owned()?)?;
        loop {
            requests.readable().await?;
            compositor.dispatch_all_clients(&mut ())?;
            compositor.flush(None)?;
        }
    }

    #[derive(Debug, PartialEq)]
    struct Transfer {
        writable: bool,
        autostop: bool,
        inodes: Vec<u64>,
    }

    type Transfers = Arc<Mutex<HashMap<String, Transfer>>>;

    struct Portal {
        transfers: Transfers,
        stopped: mpsc::Sender<String>,
    }

    impl Portal {
        fn new() -> (Self, Transfers, mpsc::Receiver<String>) {
            let transfers = Transfers::default();
            let (stopped, stopped_keys) = mpsc::channel();
            let portal = Self {
                transfers: transfers.clone(),
                stopped,
            };
            (portal, transfers, stopped_keys)
        }
    }

    #[zbus::interface(name = "org.freedesktop.portal.FileTransfer", crate = "ashpd::zbus")]
    impl Portal {
        #[zbus(property, name = "version")]
        fn version(&self) -> u32 {
            1
        }

        fn start_transfer(&self, options: HashMap<String, zbus::OwnedVariant>) -> String {
            let option = |name| bool::try_from(options[name].clone()).unwrap();
            let mut transfers = self.transfers.lock().unwrap();
            let key = format!("key {}", transfers.len());
            let transfer = Transfer {
                writable: option("writable"),
                autostop: option("autostop"),
                inodes: Vec::new(),
            };
            transfers.insert(key.clone(), transfer);
            key
        }

        fn add_files(
            &self,
            key: String,
            files: Vec<zbus::OwnedFd>,
            _options: HashMap<String, zbus::OwnedVariant>,
        ) -> zbus::fdo::Result<()> {
            if files.len() > 16 {
                return Err(zbus::fdo::Error::LimitsExceeded("too many files".into()));
            }
            for file in files {
                let file = File::from(OwnedFd::from(file)).metadata().unwrap();
                if !file.is_file() {
                    return Err(zbus::fdo::Error::InvalidArgs("not a file".into()));
                }
                let mut transfers = self.transfers.lock().unwrap();
                transfers.get_mut(&key).unwrap().inodes.push(file.ino());
            }
            Ok(())
        }

        fn stop_transfer(&self, key: String) {
            self.stopped.send(key).unwrap();
        }
    }

    struct Session {
        window: Box<dyn PlatformWindow>,
        _client: WaylandConnection,
        event_loop: calloop::EventLoop<'static, ()>,
        compositor: Handle,
        drags: mpsc::Receiver<(ObjectId, Vec<String>)>,
        _running: Box<dyn Any>,
    }

    impl Session {
        fn start(portal: Option<Portal>) -> Self {
            let bus = portal.map(|portal| {
                let bus = zbus::connection::Builder::session()
                    .name("org.freedesktop.portal.Documents")
                    .serve_at("/org/freedesktop/portal/documents", portal);
                block_on(bus.build()).unwrap()
            });

            let (drag_sender, drags) = mpsc::channel();
            let globals = Arc::new(Compositor {
                offers: Mutex::default(),
                drags: drag_sender,
            });
            let (client, server) = UnixStream::pair().unwrap();
            let backend = Backend::new().unwrap();
            let mut compositor = backend.handle();
            compositor.insert_client(server, globals.clone()).unwrap();
            for (interface, version) in [
                (WlCompositor::interface(), 6),
                (wl_shm::WlShm::interface(), 1),
                (WlSeat::interface(), 7),
                (WlOutput::interface(), 4),
                (XdgWmBase::interface(), 6),
                (WlDataDeviceManager::interface(), 3),
            ] {
                compositor.create_global::<()>(interface, version, globals.clone());
            }
            thread::spawn(move || block_on(serve(backend)));

            let event_loop = calloop::EventLoop::try_new().unwrap();
            let (common, main_receiver, power_receiver) = LinuxCommon::new(event_loop.get_signal());
            let client = WaylandConnection::attach(
                event_loop.handle(),
                Rc::new(RefCell::new(common)),
                &GraphicalEnvironment::default(),
                Some(client),
                None,
            )
            .unwrap();
            let params = WindowParams {
                window_bounds: WindowBounds::Windowed(Bounds::new(
                    Point::default(),
                    size(px(400.), px(300.)),
                )),
                titlebar: None,
                kind: WindowKind::Normal,
                is_movable: true,
                app_owns_titlebar_drag: false,
                is_resizable: true,
                is_minimizable: true,
                focus: true,
                show: true,
                icon: None,
                display_id: None,
                app_id: None,
                window_min_size: None,
            };
            let handle = WindowHandle::<Empty>::new(1.into());
            Self {
                window: client.open_window(handle.into(), params).unwrap(),
                _client: client,
                event_loop,
                compositor,
                drags,
                _running: Box::new((bus, main_receiver, power_receiver)),
            }
        }

        fn drag(&mut self, files: &[(PathBuf, bool)]) -> (ObjectId, Vec<String>) {
            let files = FileDragPaths::new(files.iter().cloned());
            let payload = ExternalDragPayload::Files(files);
            assert!(self.window.start_external_drag(&payload));
            self.event_loop.dispatch(Duration::ZERO, &mut ()).unwrap();
            self.drags.recv_timeout(TIMEOUT).unwrap()
        }

        fn drag_with_key(&mut self, files: &[(PathBuf, bool)]) -> ObjectId {
            let deadline = Instant::now() + TIMEOUT;
            loop {
                let (source, offers) = self.drag(files);
                if offers != [PATHS] || Instant::now() > deadline {
                    assert_eq!(offers, [PATHS, KEY]);
                    return source;
                }
                self.end(&source, wl_data_source::EVT_CANCELLED_OPCODE);
            }
        }

        fn end(&mut self, source: &ObjectId, opcode: u16) {
            let event = message!(source.clone(), opcode, []);
            self.compositor.send_event(event).unwrap();
            self.compositor.flush(None).unwrap();
            self.event_loop.dispatch(Duration::ZERO, &mut ()).unwrap();
        }

        fn read(&mut self, source: &ObjectId, mime_type: &str) -> String {
            let (mut reader, writer) = io::pipe().unwrap();
            let mime_type = Argument::Str(Some(Box::new(CString::new(mime_type).unwrap())));
            let file = Argument::Fd(writer.as_raw_fd());
            let send = wl_data_source::EVT_SEND_OPCODE;
            let event = message!(source.clone(), send, [mime_type, file]);
            self.compositor.send_event(event).unwrap();
            self.compositor.flush(None).unwrap();
            drop(writer);
            for _ in 0..2 {
                self.event_loop.dispatch(Duration::ZERO, &mut ()).unwrap();
            }
            let mut contents = String::new();
            reader.read_to_string(&mut contents).unwrap();
            contents
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the test only waits for itself on a bus of its own"
    )]
    fn on_private_bus(test: &str, run: fn()) {
        if env::var_os(PRIVATE_BUS).is_some() {
            return run();
        }
        let config = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/dbus/no-services.conf");
        let (_, module) = module_path!().split_once("::").unwrap();
        let status = gpui_util::new_std_command("dbus-run-session")
            .args(["--config-file", config, "--"])
            .arg(env::current_exe().unwrap())
            .args(["--exact", &format!("{module}::{test}"), "--nocapture"])
            .env(PRIVATE_BUS, "1")
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn file(path: &str) -> (PathBuf, bool) {
        (PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path), false)
    }

    #[test]
    fn dragged_files_can_be_opened_in_a_sandbox() {
        on_private_bus("dragged_files_can_be_opened_in_a_sandbox", || {
            let (portal, transfers, stopped) = Portal::new();
            let mut session = Session::start(Some(portal));
            let files = ["Cargo.toml", "src/gpui_platform_linux.rs"].map(file);

            let unread = session.drag_with_key(&files);
            session.end(&unread, wl_data_source::EVT_CANCELLED_OPCODE);
            let source = session.drag_with_key(&files);
            let key = session.read(&source, KEY);
            let inodes = files
                .iter()
                .map(|(path, _)| fs::metadata(path).unwrap().ino());
            let transfer = Transfer {
                writable: false,
                autostop: false,
                inodes: inodes.collect(),
            };
            assert_eq!(transfers.lock().unwrap()[&key], transfer);
            assert_eq!(session.read(&source, KEY), key);
            assert_eq!(session.read(&source, PATHS).lines().count(), files.len());

            let next = session.drag_with_key(&vec![file("Cargo.toml"); 20]);
            let next_key = session.read(&next, KEY);
            assert_eq!(transfers.lock().unwrap()[&next_key].inodes.len(), 20);
            session.end(&next, wl_data_source::EVT_CANCELLED_OPCODE);
            assert_eq!(stopped.recv_timeout(TIMEOUT).unwrap(), next_key);
            session.end(&source, wl_data_source::EVT_DND_FINISHED_OPCODE);
            assert_eq!(stopped.recv_timeout(TIMEOUT).unwrap(), key);
            assert_eq!(transfers.lock().unwrap().len(), 2);
        });
    }

    #[test]
    fn files_the_portal_refuses_keep_their_paths() {
        on_private_bus("files_the_portal_refuses_keep_their_paths", || {
            let (portal, _, stopped) = Portal::new();
            let mut session = Session::start(Some(portal));

            let source = session.drag_with_key(&[file("/dev/null")]);
            assert_eq!(session.read(&source, KEY), "");
            assert_eq!(session.read(&source, PATHS), "file:///dev/null\r\n");
            stopped.recv_timeout(TIMEOUT).unwrap();

            let (_, offers) = session.drag(&[("/dev".into(), true)]);
            assert_eq!(offers, [PATHS]);
        });
    }

    #[test]
    fn without_a_portal_files_only_have_paths() {
        on_private_bus("without_a_portal_files_only_have_paths", || {
            let mut session = Session::start(None);
            for _ in 0..1000 {
                let (source, offers) = session.drag(&[file("Cargo.toml")]);
                assert_eq!(offers, [PATHS]);
                session.end(&source, wl_data_source::EVT_CANCELLED_OPCODE);
            }
        });
    }
}
