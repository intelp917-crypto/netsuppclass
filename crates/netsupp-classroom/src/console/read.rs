use super::*;

pub(super) struct ReadContext<'a> {
    pub(super) data_dir: &'a Path,
    pub(super) audit: Option<&'a Audit>,
}

pub(super) fn read_session(
    stream: &mut TcpStream,
    store: &SqliteStore,
    state: &Arc<Mutex<ClassroomState>>,
    key: &str,
    name: &str,
    device: &netsupp_core::DeviceId,
    context: ReadContext<'_>,
) -> anyhow::Result<()> {
    let ReadContext { data_dir, audit } = context;
    let mut last_log = Instant::now();
    let mut first_frame = true;
    loop {
        let frame = match wire::read_with(stream, HEALTH_TIMEOUT) {
            Ok(frame) => frame,
            Err(_) => {
                {
                    let mut state = lock(state);
                    state.set_online(key, false);
                }
                let _ = store.touch(key, now_ms());
                log_line(
                    data_dir,
                    &format!("device offline device={device} name={name}"),
                );
                audit_event(
                    audit,
                    "teacher",
                    "offline",
                    &format!("device={device} name={name}"),
                );
                return Ok(());
            }
        };
        match Message::from_frame(&frame)? {
            Message::Health { uptime_secs, user } => {
                let at = now_ms();
                store.touch(key, at)?;
                {
                    let mut state = lock(state);
                    state.touch(key, at);
                }
                if last_log.elapsed() >= Duration::from_secs(5) {
                    log_line(
                        data_dir,
                        &format!("health device={device} uptime_secs={uptime_secs} user={user}"),
                    );
                    last_log = Instant::now();
                }
            }
            Message::Thumbnail {
                width,
                height,
                data,
            } => {
                if data.is_empty() || data.len() > netsupp_protocol::message::MAX_THUMBNAIL {
                    log_line(
                        data_dir,
                        &format!("a thumbnail with the wrong size was ignored device={device}"),
                    );
                    continue;
                }
                {
                    let mut state = lock(state);
                    state.set_thumbnail(
                        key,
                        Thumbnail {
                            width,
                            height,
                            data,
                        },
                    );
                }
                if first_frame {
                    log_line(
                        data_dir,
                        &format!("thumbnail device={device} {width}x{height}"),
                    );
                    first_frame = false;
                }
            }
            Message::CommandResult { id, ok, detail } => {
                {
                    let mut state = lock(state);
                    state.set_command(
                        key,
                        CommandView {
                            ok,
                            detail: detail.clone(),
                            at_ms: now_ms(),
                        },
                    );
                }
                log_line(
                    data_dir,
                    &format!("command result device={device} id={id} ok={ok} {detail}"),
                );
                audit_event(
                    audit,
                    "student",
                    "command_result",
                    &format!("device={device} id={id} ok={ok} {detail}"),
                );
            }
            Message::FileResult { id, ok, detail } => {
                {
                    let mut state = lock(state);
                    state.finish_transfer(key, ok, detail.clone());
                }
                if ok {
                    log_line(
                        data_dir,
                        &format!("file delivered device={device} id={id} {detail}"),
                    );
                    audit_event(
                        audit,
                        "student",
                        "file_delivered",
                        &format!("device={device} id={id} {detail}"),
                    );
                } else {
                    log_line(
                        data_dir,
                        &format!("file failed device={device} id={id} {detail}"),
                    );
                    audit_event(
                        audit,
                        "student",
                        "file_failed",
                        &format!("device={device} id={id} {detail}"),
                    );
                }
            }
            Message::AssignmentResult { id, ok, detail } => {
                lock(state).finish_assignment(key, ok, detail.clone(), now_ms());
                log_line(
                    data_dir,
                    &format!("assignment result device={device} id={id} ok={ok} {detail}"),
                );
                audit_event(
                    audit,
                    "student",
                    if ok {
                        "assignment_saved"
                    } else {
                        "assignment_late"
                    },
                    &format!("device={device} id={id} {detail}"),
                );
            }
            Message::LessonResult { id, ok, detail } => {
                lock(state).finish_lesson(key, ok, detail.clone(), now_ms());
                log_line(
                    data_dir,
                    &format!("lesson result device={device} id={id} ok={ok} {detail}"),
                );
                audit_event(
                    audit,
                    "student",
                    if ok { "lesson_saved" } else { "lesson_refused" },
                    &format!("device={device} id={id} {detail}"),
                );
            }
            Message::Inventory {
                hostname,
                os,
                ip,
                user,
                room,
                battery_percent,
                wifi_ssid,
                wifi_signal,
                usb_count,
            } => {
                let at = now_ms();
                let record = DeviceInfoRecord {
                    device_id: key.to_string(),
                    hostname: hostname.clone(),
                    os: os.clone(),
                    ip: ip.clone(),
                    user: user.clone(),
                    room: room.clone(),
                    battery_percent,
                    wifi_ssid: wifi_ssid.clone(),
                    wifi_signal,
                    usb_count,
                    updated_ms: at,
                };
                store.upsert_info(&record)?;
                lock(state).set_info(
                    key,
                    DeviceInfoView {
                        hostname,
                        os,
                        ip,
                        user,
                        room,
                        battery_percent,
                        wifi_ssid,
                        wifi_signal,
                        usb_count,
                        updated_ms: at,
                    },
                );
                log_line(
                    data_dir,
                    &format!(
                        "inventory device={device} ip={} room={} battery={:?} usb={:?}",
                        record.ip, record.room, record.battery_percent, record.usb_count
                    ),
                );
            }
            Message::ScreenKeyframe => {
                // The student's decoder lost the picture: the next frame is a
                // keyframe rather than up to a second of smeared blocks. The
                // share's own log line already says `keyframe=true`, so this
                // is not a line per request.
                crate::screen::request_keyframe();
            }
            Message::AskHelp { text } => {
                {
                    let mut state = lock(state);
                    state.set_help(
                        key,
                        HelpView {
                            text: text.clone(),
                            at_ms: now_ms(),
                        },
                    );
                }
                log_line(
                    data_dir,
                    &format!("help request device={device} text={text}"),
                );
                audit_event(
                    audit,
                    "student",
                    "help",
                    &format!("device={device} text={text}"),
                );
            }
            _ => {}
        }
    }
}
