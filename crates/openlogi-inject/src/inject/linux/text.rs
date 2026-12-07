//! Literal text input on the desktop accessibility bus. A uinput device emits
//! physical keys, which cannot express arbitrary Unicode independently of the
//! layout, input method and application shortcuts.

use std::sync::{LazyLock, mpsc};
use std::time::{Duration, Instant};

use atspi::proxy::{
    accessible::AccessibleProxyBlocking as Accessible, bus::BusProxyBlocking,
    collection::CollectionProxyBlocking as Collection,
    editable_text::EditableTextProxyBlocking as Editable, text::TextProxyBlocking as Text,
};
use atspi::{
    Granularity, Interface, MatchType, ObjectMatchRule, ObjectRefOwned, Role, SortOrder, State,
};
use zbus::blocking::{Connection, connection::Builder, proxy::Builder as ProxyBuilder};
use zbus::proxy::{CacheProperties, Defaults};

const LOOKUP_TIME: Duration = Duration::from_secs(1);
const CALL_TIMEOUT: Duration = Duration::from_millis(300);

const QUEUE_CAPACITY: usize = 8;

enum TextJob {
    Standalone(String, Instant),
    Workflow(String, mpsc::SyncSender<()>),
}

static QUEUE: LazyLock<Option<mpsc::SyncSender<TextJob>>> = LazyLock::new(|| {
    worker(|input, deadline| {
        if !input.is_empty()
            && let Err(reason) = insert(input, deadline)
        {
            tracing::warn!(
                ?reason,
                "Type Text could not complete in the focused editable field"
            );
        }
    })
});

fn worker(run: impl Fn(&str, Instant) + Send + 'static) -> Option<mpsc::SyncSender<TextJob>> {
    let (queue, jobs) = mpsc::sync_channel(QUEUE_CAPACITY);
    std::thread::Builder::new()
        .name("openlogi-text".into())
        .spawn(move || {
            for job in jobs {
                match job {
                    TextJob::Standalone(input, deadline) => {
                        if Instant::now() < deadline {
                            run(&input, deadline);
                        } else {
                            tracing::warn!("expired Type Text request skipped");
                        }
                    }
                    TextJob::Workflow(input, done) => {
                        run(&input, Instant::now() + LOOKUP_TIME);
                        let _ = done.send(());
                    }
                }
            }
        })
        .ok()?;
    Some(queue)
}

// The action dispatcher also releases held buttons. Never wait for another
// process, a busy field, or space in the text queue on that thread.
pub(super) fn enqueue(input: &str) {
    if !input.is_empty()
        && !QUEUE.as_ref().is_some_and(|queue| {
            queue
                .try_send(TextJob::Standalone(
                    input.to_owned(),
                    Instant::now() + LOOKUP_TIME,
                ))
                .is_ok()
        })
    {
        tracing::warn!("Type Text worker unavailable or full");
    }
}

// Workflow steps already run on a separate thread. A following shortcut or
// delay must begin after this edit (or its rejection) has finished.
pub(super) fn write_and_wait(input: &str) {
    let (done, finished) = mpsc::sync_channel(1);
    if QUEUE.as_ref().is_none_or(|queue| {
        queue
            .send(TextJob::Workflow(input.to_owned(), done))
            .is_err()
    }) || finished.recv().is_err()
    {
        tracing::warn!("Type Text worker unavailable");
    }
}

fn proxy<'a, P>(bus: &Connection, object: &'a ObjectRefOwned) -> zbus::Result<P>
where
    P: Defaults + From<zbus::Proxy<'a>>,
{
    ProxyBuilder::<P>::new(bus)
        .destination(
            object
                .name_as_str()
                .ok_or(zbus::Error::Failure("null accessibility object".into()))?,
        )?
        .path(object.path_as_str())?
        .cache_properties(CacheProperties::No)
        .build()
}

fn active_window(bus: &Connection, deadline: Instant) -> zbus::Result<Option<ObjectRefOwned>> {
    let desktop = Accessible::builder(bus)
        .destination("org.a11y.atspi.Registry")?
        .cache_properties(CacheProperties::No)
        .build()?;
    let mut active = None;
    for app in desktop.get_children()? {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        // A client may have exited or stopped responding since registration.
        let Ok(windows) = proxy::<Accessible>(bus, &app)?.get_children() else {
            continue;
        };
        for window in windows {
            if Instant::now() >= deadline {
                return Ok(None);
            }
            if proxy::<Accessible>(bus, &window)?
                .get_state()
                .is_ok_and(|states| states.contains(State::Active))
            {
                if active.is_some() {
                    return Ok(None);
                }
                active = Some(window);
            }
        }
    }
    Ok(active)
}

fn focused_editor(
    bus: &Connection,
    window: &ObjectRefOwned,
    deadline: Instant,
) -> zbus::Result<Option<ObjectRefOwned>> {
    let frame = proxy::<Accessible>(bus, window)?;
    if frame.get_interfaces()?.contains(Interface::Collection) {
        // A Collection can search a large document inside the app in one call.
        // ATK needs MatchAll even for the empty parts of the match rule.
        let rule = ObjectMatchRule::builder()
            .states([State::Focused, State::Editable], MatchType::All)
            .attributes(std::collections::HashMap::new(), MatchType::All)
            .roles(&[], MatchType::All)
            .interfaces(std::iter::empty::<Interface>(), MatchType::All)
            .build();
        if let Ok(mut matches) =
            proxy::<Collection>(bus, window)?.get_matches(rule, SortOrder::Canonical, 2, true)
        {
            return Ok((matches.len() == 1).then(|| matches.remove(0)));
        }
    }
    // GTK 4 does not implement Collection.
    // Query state and children only. No window titles or field contents are needed.
    let mut pending = frame.get_children()?;
    while let Some(node) = pending.pop() {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        let accessible = proxy::<Accessible>(bus, &node)?;
        if accessible
            .get_state()?
            .contains(State::Focused | State::Editable)
        {
            let interfaces = accessible.get_interfaces()?;
            if interfaces.contains(Interface::EditableText) && interfaces.contains(Interface::Text)
            {
                drop(accessible);
                return Ok(Some(node));
            }
        }
        pending.extend(accessible.get_children()?);
    }
    Ok(None)
}

#[derive(Debug)]
enum TextError {
    InvalidText,
    NoFocusedEditableField,
    FieldRejectedEdit,
    AccessibilityUnavailable,
    EditUnconfirmed,
}

impl From<zbus::Error> for TextError {
    fn from(_: zbus::Error) -> Self {
        // An application's D-Bus error may quote the text it was sent.
        Self::AccessibilityUnavailable
    }
}

/// Some GTK entries expose an ordinary Text role and reveal the underlying
/// value through GetText even while their rendered character is a password
/// bullet. Check the rendered character before reading a selection to undo.
fn selected_text(field: &Text<'_>, start: i32, end: i32, count: i32) -> Result<String, TextError> {
    if count == 0 {
        return Ok(String::new());
    }
    let sample = start.min(count - 1);
    let (displayed, _, _) = field.get_string_at_offset(sample, Granularity::Char)?;
    if displayed.is_empty() || matches!(displayed.as_str(), "•" | "●" | "∙" | "◦" | "⁕" | "*")
    {
        return Err(TextError::NoFocusedEditableField);
    }
    if start == end {
        return Ok(String::new());
    }
    let selected = field.get_text(start, end)?;
    if !selected.starts_with(&displayed) && !displayed.starts_with(&selected) {
        return Err(TextError::NoFocusedEditableField);
    }
    // A custom mask may happen to equal the first selected character. A
    // different selected character must also appear as itself in the layout.
    let first = selected
        .chars()
        .next()
        .ok_or(TextError::FieldRejectedEdit)?;
    if let Some((index, ch)) = selected.chars().enumerate().find(|(_, ch)| *ch != first) {
        let offset = i32::try_from(index)
            .ok()
            .and_then(|i| start.checked_add(i))
            .ok_or(TextError::InvalidText)?;
        let (glyph, begin, _) = field.get_string_at_offset(offset, Granularity::Char)?;
        let within = offset
            .checked_sub(begin)
            .and_then(|i| usize::try_from(i).ok())
            .ok_or(TextError::FieldRejectedEdit)?;
        if glyph.chars().nth(within) != Some(ch) {
            return Err(TextError::NoFocusedEditableField);
        }
    }
    Ok(selected)
}

fn insert(input: &str, deadline: Instant) -> Result<(), TextError> {
    let bytes = i32::try_from(input.len()).map_err(|_| TextError::InvalidText)?;
    // D-Bus strings cannot contain NUL. Validate before modifying the field.
    if input.contains('\0') {
        return Err(TextError::InvalidText);
    }
    let chars = i32::try_from(input.chars().count()).map_err(|_| TextError::InvalidText)?;
    let session = Builder::session()?.method_timeout(CALL_TIMEOUT).build()?;
    let address = BusProxyBlocking::new(&session)?.get_address()?;
    let bus = Builder::address(address.as_str())?
        .method_timeout(CALL_TIMEOUT)
        .build()?;
    let window = active_window(&bus, deadline)?.ok_or(TextError::NoFocusedEditableField)?;
    let editor =
        focused_editor(&bus, &window, deadline)?.ok_or(TextError::NoFocusedEditableField)?;
    let field: Text = proxy(&bus, &editor)?;
    let editable: Editable = proxy(&bus, &editor)?;
    let accessible: Accessible = proxy(&bus, &editor)?;
    // Protected fields can return mask characters in place of selected text.
    if accessible.get_role()? == Role::PasswordText {
        return Err(TextError::NoFocusedEditableField);
    }
    let old_count = field.character_count()?;
    let caret = field.caret_offset()?;
    // atspi-proxies 0.13 spells this method GetNselections on the wire.
    let selection_count: i32 = field.inner().call("GetNSelections", &())?;
    let (start, end) = match selection_count {
        0 => (caret, caret),
        1 => {
            let (a, b) = field.get_selection(0)?;
            (a.min(b), a.max(b))
        }
        _ => return Err(TextError::FieldRejectedEdit),
    };
    if start < 0 || end > old_count || (caret != start && caret != end) {
        return Err(TextError::FieldRejectedEdit);
    }
    let new_caret = start.checked_add(chars).ok_or(TextError::InvalidText)?;
    let remaining = old_count - (end - start);
    let selected = selected_text(&field, start, end, old_count)?;
    if i32::try_from(selected.chars().count()) != Ok(end - start) {
        return Err(TextError::FieldRejectedEdit);
    }
    let original_bytes = i32::try_from(selected.len()).map_err(|_| TextError::FieldRejectedEdit)?;
    if Instant::now() >= deadline
        || !proxy::<Accessible>(&bus, &window)?
            .get_state()?
            .contains(State::Active)
        || !accessible
            .get_state()?
            .contains(State::Focused | State::Editable)
    {
        return Err(TextError::NoFocusedEditableField);
    }

    // Make room before the insert: a full bounded field can replace selected
    // characters even though it cannot append any more. Keep just the user's
    // selection transiently so a field that clips or rejects can be restored.
    if start != end && (!editable.delete_text(start, end)? || field.character_count()? != remaining)
    {
        return Err(TextError::EditUnconfirmed);
    }
    let accepted = editable.insert_text(start, input, bytes);
    let count = field
        .character_count()?
        .checked_sub(remaining)
        .ok_or(TextError::EditUnconfirmed)?;
    if !(0..=chars).contains(&count) {
        return Err(TextError::EditUnconfirmed);
    }
    let inserted_end = start + count;
    if count == chars && matches!(accepted, Ok(true)) && field.set_caret_offset(new_caret)? {
        return Ok(());
    }
    // Only undo a prefix this request inserted. A concurrent edit must not
    // be removed if the field no longer contains what the request produced.
    if count != 0 {
        let prefix = field.get_text(start, inserted_end)?;
        if i32::try_from(prefix.chars().count()) != Ok(count)
            || !input.starts_with(&prefix)
            || !editable.delete_text(start, inserted_end)?
            || field.character_count()? != remaining
        {
            return Err(TextError::EditUnconfirmed);
        }
    }
    if start == end {
        if !field.set_caret_offset(caret)? {
            return Err(TextError::EditUnconfirmed);
        }
    } else {
        let (anchor, cursor) = if caret == start {
            (end, start)
        } else {
            (start, end)
        };
        if !editable.insert_text(start, &selected, original_bytes)?
            || field.character_count()? != old_count
            || !field.add_selection(anchor, cursor)?
        {
            return Err(TextError::EditUnconfirmed);
        }
    }
    Err(TextError::FieldRejectedEdit)
}

#[cfg(test)]
mod tests {
    use std::{env, path::Path, process::Command};

    use super::*;
    use openlogi_core::binding::Action;

    #[test]
    fn queued_text_keeps_the_dispatcher_free_and_preserves_workflow_order() {
        let (started, observing) = mpsc::sync_channel(1);
        let (release, blocked) = mpsc::sync_channel(1);
        let (seen, written) = mpsc::channel();
        let queue = worker(move |text, _| {
            if text == "first" {
                started.send(()).unwrap();
                blocked.recv().unwrap();
            }
            seen.send(text.to_owned()).unwrap();
        })
        .unwrap();
        queue
            .try_send(TextJob::Standalone(
                "first".into(),
                Instant::now() + LOOKUP_TIME,
            ))
            .unwrap();
        observing.recv_timeout(LOOKUP_TIME).unwrap();
        let (done, finished) = mpsc::sync_channel(1);
        queue
            .try_send(TextJob::Workflow("second".into(), done))
            .unwrap();
        for _ in 1..QUEUE_CAPACITY {
            queue
                .try_send(TextJob::Standalone(String::new(), Instant::now()))
                .unwrap();
        }
        assert!(matches!(
            queue.try_send(TextJob::Standalone("excess".into(), Instant::now())),
            Err(mpsc::TrySendError::Full(_))
        ));
        assert_eq!(finished.try_recv(), Err(mpsc::TryRecvError::Empty));
        release.send(()).unwrap();
        finished.recv_timeout(LOOKUP_TIME).unwrap();
        drop(queue);
        assert_eq!(written.into_iter().collect::<Vec<_>>(), ["first", "second"]);
    }

    #[test]
    #[ignore = "starts a private GTK desktop with Xvfb and dbus-run-session"]
    fn types_into_the_focused_editor() {
        if let Ok(mode) = env::var("OPENLOGI_PRIVATE_TEXT_FIXTURE") {
            let text = match mode.as_str() {
                "unicode" => "Việt 🤖 e\u{301}\n",
                "pair" | "protected" => "XY",
                "over" => "WXYZ",
                _ => panic!("unknown private fixture case"),
            };
            crate::execute(&Action::TypeText(text.into()));
            write_and_wait("");
            return;
        }
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/gtk_text_fixture.py");
        let status = Command::new("python3")
            .arg(fixture)
            .arg(env::current_exe().unwrap())
            .status()
            .expect("start private GTK fixture");
        assert!(status.success(), "GTK input fixture exited with {status}");
    }
}
