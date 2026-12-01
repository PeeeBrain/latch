// Adapted from the GPUI input example (Apache-2.0). No undo buffer; masked values never enter shaped text.
use crate::theme::{Color, Palette};
use crate::ui;
use std::ops::Range;

use gpui_kit::TestSupportExt as _;
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, KeyBinding, KeyDownEvent,
    KeyUpEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad,
    Pixels, Point, ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle,
    Window, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::*;
use zeroize::Zeroizing;

gpui_kit::actions!(
    text_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        SelectAll,
        Home,
        End,
        ShowCharacterPalette,
        Paste,
        Cut,
        Copy,
    ]
);

pub struct TextInput {
    focus_handle: FocusHandle,
    content: Zeroizing<String>,
    masked: bool,
    secret: bool,
    read_only: bool,
    bare: bool,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    scroll: Pixels,
    is_selecting: bool,
}

/// Set while Ctrl/Cmd+Shift+H is down, so its repeats never toggle again. X11
/// reports repeats as fresh presses, and one may land in another field after a
/// click, so this is shared by every field. Any key release clears it.
#[derive(Default)]
struct PeekHeld(bool);
impl gpui_kit::Global for PeekHeld {}

impl TextInput {
    pub fn new(label: &str, masked: bool, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: Zeroizing::new(String::new()),
            masked,
            secret: masked,
            read_only: false,
            bare: false,
            placeholder: label.to_owned().into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            scroll: px(0.),
            is_selecting: false,
        }
    }
    /// Borderless, larger variant for the shell header search.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }
    pub fn value(&self) -> &str {
        &self.content
    }
    pub fn read_only(&mut self) {
        self.read_only = true;
    }
    pub fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        self.masked = masked;
        self.last_layout = None;
        cx.notify();
    }
    /// Shows or hides an editable secret. Read-only secrets are revealed by
    /// their owner, which also masks them again.
    fn toggle_mask(&mut self, cx: &mut Context<Self>) {
        if self.secret && !self.read_only {
            self.set_masked(!self.masked, cx);
        }
    }

    /// Ctrl/Cmd+Shift+H toggles an editable secret once per press; a held
    /// key's repeats are swallowed, so release timing never decides the state.
    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let chord = gpui_kit::Modifiers {
            shift: true,
            ..gpui_kit::Modifiers::secondary_key()
        };
        if event.keystroke.key != "h" || event.keystroke.modifiers != chord {
            return;
        }
        // Every field records the hold, so a press that began elsewhere never
        // reveals the secret it is clicked into.
        let held = cx.default_global::<PeekHeld>();
        let fresh = !event.is_held && !held.0;
        held.0 = true;
        if self.secret && !self.read_only {
            cx.stop_propagation();
            if fresh {
                self.toggle_mask(cx);
            }
        }
    }

    fn on_key_up(&mut self, _: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.default_global::<PeekHeld>().0 = false;
    }
    /// Masks a shown editable secret again.
    pub fn hide(&mut self, cx: &mut Context<Self>) {
        // Its key-up may go to another window.
        cx.default_global::<PeekHeld>().0 = false;
        if self.secret && !self.read_only && !self.masked {
            self.set_masked(true, cx);
        }
    }
    pub fn composing(&self) -> bool {
        self.marked_range.is_some()
    }
    /// Replaces the value; a secret starts masked again.
    pub fn set_value(&mut self, value: String, cx: &mut Context<Self>) {
        self.reset();
        self.masked = self.secret;
        self.content = Zeroizing::new(value);
        self.selected_range = self.content.len()..self.content.len();
        cx.notify();
    }
    fn display_offset(&self, offset: usize) -> usize {
        if self.masked {
            self.offset_to_utf16(offset) * '•'.len_utf8()
        } else {
            offset
        }
    }
    pub(crate) fn display_text(&self) -> SharedString {
        if self.masked {
            "•".repeat(self.content.encode_utf16().count()).into()
        } else {
            // Keep single-line shaping and byte offsets without changing the value.
            self.content.replace(['\n', '\r'], " ").into()
        }
    }
    fn replace(&mut self, range: Range<usize>, text: &str) -> bool {
        if self.read_only
            || (!self.secret && text.contains(['\n', '\r']))
            || self.content.len() - range.len() + text.len() > 4096
        {
            return false;
        }
        let mut next = Zeroizing::new(String::with_capacity(
            self.content.len() - range.len() + text.len(),
        ));
        next.push_str(&self.content[..range.start]);
        next.push_str(text);
        next.push_str(&self.content[range.end..]);
        self.content = next;
        true
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx)
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx)
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    /// Start of the previous word, or end of the next. Masked values jump to
    /// the ends so word structure never leaks.
    fn word_boundary(&self, forward: bool) -> usize {
        let cursor = self.cursor_offset();
        let words = self.content.unicode_word_indices();
        if self.masked {
            if forward { self.content.len() } else { 0 }
        } else if forward {
            words
                .map(|(start, word)| start + word.len())
                .find(|&end| end > cursor)
                .unwrap_or(self.content.len())
        } else {
            words
                .rev()
                .map(|(start, _)| start)
                .find(|&start| start < cursor)
                .unwrap_or(0)
        }
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_boundary(false), cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_boundary(true), cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_boundary(false), cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_boundary(true), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx)
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if self.cursor_offset() == prev {
                window.play_system_bell();
                return;
            }
            self.select_to(prev, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if self.cursor_offset() == next {
                window.play_system_bell();
                return;
            }
            self.select_to(next, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        self.is_selecting = true;

        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let text = Zeroizing::new(text);
        if self.secret {
            // Clipboard secrets bypass shortcut-character filtering.
            self.insert_verbatim(None, &text, cx);
        } else {
            self.insert_text(None, &text.replace("\n", " "), cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.secret && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }
    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if !self.secret && !self.read_only && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.insert_text(None, "", cx)
        }
    }

    /// Replaces the given range, else the marked text, else the selection.
    fn insert_text(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        cx: &mut Context<Self>,
    ) {
        // Ctrl chords such as Ctrl+K can also deliver their control character;
        // a single-line field drops it instead of replacing the selection.
        let filtered = Zeroizing::new(
            new_text
                .chars()
                .filter(|ch| !ch.is_control())
                .collect::<String>(),
        );
        if filtered.is_empty() && !new_text.is_empty() {
            return;
        }
        self.insert_verbatim(range_utf16, &filtered, cx);
    }

    fn insert_verbatim(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        if !self.replace(range.clone(), new_text) {
            return;
        }
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.marked_range.take();
        cx.notify();
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }

        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        let index = line.closest_index_for_x(position.x - bounds.left() + self.scroll);
        if self.masked {
            self.offset_from_utf16(index / '•'.len_utf8())
        } else {
            index
        }
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        Self::utf8_offset(&self.content, offset)
    }
    fn utf8_offset(text: &str, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;

        for ch in text.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }

        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;

        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }

        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    fn reset(&mut self) {
        self.content = Zeroizing::new(String::new());
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.last_bounds = None;
        self.scroll = px(0.);
        self.is_selecting = false;
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(if self.secret {
            "•".repeat(self.content[range].encode_utf16().count())
        } else {
            self.content[range].to_string()
        })
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A Ctrl chord is a shortcut, never typing, but Windows can still
        // deliver its character (Ctrl+, types ","). AltGr reports Ctrl+Alt.
        let modifiers = window.modifiers();
        if modifiers.control && !modifiers.alt {
            return;
        }
        self.insert_text(range_utf16, new_text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        if !self.replace(range.clone(), new_text) {
            return;
        }
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|selected| {
                range.start + Self::utf8_offset(new_text, selected.start)
                    ..range.start + Self::utf8_offset(new_text, selected.end)
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());

        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() + last_layout.x_for_index(self.display_offset(range.start))
                    - self.scroll,
                bounds.top(),
            ),
            point(
                bounds.left() + last_layout.x_for_index(self.display_offset(range.end))
                    - self.scroll,
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui_kit::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;

        let index = last_layout.index_for_x(line_point.x + self.scroll)?;
        Some(if self.masked {
            index / '•'.len_utf8()
        } else {
            self.offset_to_utf16(index)
        })
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    scroll: Pixels,
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl IntoElement for TextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui_kit::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui_kit::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.display_text();
        let selected_range = input.display_offset(input.selected_range.start)
            ..input.display_offset(input.selected_range.end);
        let cursor = input.display_offset(input.cursor_offset());
        let style = window.text_style();

        let (display_text, text_color) = if content.is_empty() {
            (
                input.placeholder.clone(),
                cx.global::<Palette>().color(Color::Placeholder),
            )
        } else {
            (content, style.color)
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let marked = input
            .marked_range
            .as_ref()
            .map(|r| input.display_offset(r.start)..input.display_offset(r.end));
        let runs = if let Some(marked_range) = marked.as_ref() {
            vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked_range.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let cursor_pos = line.x_for_index(cursor);
        let scroll = (cursor_pos - bounds.size.width + px(2.)).max(px(0.));
        let text_left = bounds.left() - scroll;
        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(text_left + cursor_pos, bounds.top()),
                        size(px(2.), bounds.bottom() - bounds.top()),
                    ),
                    cx.global::<Palette>().color(Color::Focus),
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(
                            text_left + line.x_for_index(selected_range.start),
                            bounds.top(),
                        ),
                        point(
                            text_left + line.x_for_index(selected_range.end),
                            bounds.bottom(),
                        ),
                    ),
                    cx.global::<Palette>().color(Color::Selection),
                )),
                None,
            )
        };
        PrepaintState {
            scroll,
            line: Some(line),
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui_kit::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection)
        }
        let line = prepaint.line.take().unwrap();
        line.paint(
            point(bounds.left() - prepaint.scroll, bounds.top()),
            window.line_height(),
            gpui_kit::TextAlign::Left,
            None,
            window,
            cx,
        )
        .unwrap();

        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }

        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll = prepaint.scroll;
        });
    }
}

impl TextInput {
    /// Trailing eye that shows or hides an editable secret, like Ctrl/Cmd+Shift+H.
    /// It focuses the field but leaves the cursor and selection where they were.
    fn peek_toggle(&self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = palette.color(Color::Muted);
        let text = palette.color(Color::InputText);
        let (icon, verb) = if self.masked {
            (ui::Icon::Eye, "Show")
        } else {
            (ui::Icon::EyeOff, "Hide")
        };
        let label = format!("{verb} {}", self.placeholder);
        div()
            .id("peek")
            .flex_shrink_0()
            .role(gpui_kit::Role::Button)
            .aria_label(label)
            .cursor(CursorStyle::PointingHand)
            .text_color(muted)
            .hover(move |style| style.text_color(text))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus_handle, cx);
                    this.toggle_mask(cx);
                }),
            )
            // Screen readers activate it the same way, without moving the cursor.
            .on_a11y_action(gpui_kit::AccessibleAction::Click, {
                let input = cx.entity().downgrade();
                move |_, window, cx| {
                    let _ = input.update(cx, |this, cx| {
                        window.focus(&this.focus_handle, cx);
                        this.toggle_mask(cx);
                    });
                }
            })
            .child(icon)
            .test_support()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.global::<Palette>().clone();
        let border = palette.color(Color::Border);
        let focus = palette.color(Color::Focus);
        let bare = self.bare;
        let peek = self.secret && !self.read_only;
        // A shown secret hides again once its field loses focus, which redraws.
        if peek && !self.masked && !self.focus_handle.is_focused(window) {
            self.masked = true;
            self.last_layout = None;
        }
        div()
            .flex()
            .id("input")
            .role(if self.secret {
                gpui_kit::Role::PasswordInput
            } else {
                gpui_kit::Role::TextInput
            })
            .aria_label(self.placeholder.clone())
            .when(!self.secret, |field| {
                field.aria_value(self.content.to_string())
            })
            .key_context("TextInput")
            .track_focus(&self.focus_handle(cx).tab_stop(true))
            .cursor(CursorStyle::IBeam)
            .overflow_hidden()
            .w_full()
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::show_character_palette))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_key_up(cx.listener(Self::on_key_up))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .text_color(palette.color(Color::InputText))
            .when(bare, |field| {
                field
                    .line_height(px(24.))
                    .text_size(px(ui::TEXT_LG))
                    .child(div().w_full().child(TextElement { input: cx.entity() }))
            })
            .when(!bare, |field| {
                field
                    .rounded(px(ui::RADIUS - 2.))
                    .border_1()
                    .border_color(border)
                    .focus(move |style| style.border_color(focus))
                    .bg(palette.color(Color::Input))
                    .line_height(px(20.))
                    .text_size(px(ui::TEXT))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(10.))
                            .py(px(6.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(TextElement { input: cx.entity() }),
                            )
                            .when(peek, |row| row.child(self.peek_toggle(&palette, cx))),
                    )
            })
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("TextInput")),
        KeyBinding::new("delete", Delete, Some("TextInput")),
        KeyBinding::new("left", Left, Some("TextInput")),
        KeyBinding::new("right", Right, Some("TextInput")),
        KeyBinding::new("shift-left", SelectLeft, Some("TextInput")),
        KeyBinding::new("shift-right", SelectRight, Some("TextInput")),
        KeyBinding::new("ctrl-left", WordLeft, Some("TextInput")),
        KeyBinding::new("ctrl-right", WordRight, Some("TextInput")),
        KeyBinding::new("alt-left", WordLeft, Some("TextInput")),
        KeyBinding::new("alt-right", WordRight, Some("TextInput")),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, Some("TextInput")),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, Some("TextInput")),
        KeyBinding::new("alt-shift-left", SelectWordLeft, Some("TextInput")),
        KeyBinding::new("alt-shift-right", SelectWordRight, Some("TextInput")),
        KeyBinding::new("home", Home, Some("TextInput")),
        KeyBinding::new("end", End, Some("TextInput")),
        KeyBinding::new("ctrl-a", SelectAll, Some("TextInput")),
        KeyBinding::new("cmd-a", SelectAll, Some("TextInput")),
        KeyBinding::new("ctrl-v", Paste, Some("TextInput")),
        KeyBinding::new("cmd-v", Paste, Some("TextInput")),
        KeyBinding::new("ctrl-c", Copy, Some("TextInput")),
        KeyBinding::new("cmd-c", Copy, Some("TextInput")),
        KeyBinding::new("ctrl-x", Cut, Some("TextInput")),
        KeyBinding::new("cmd-x", Cut, Some("TextInput")),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn masked_unicode_editing_and_composition_never_expose_the_secret(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| cx.set_global(Palette::fallback(true)));
        let window = cx.add_window(|_, cx| TextInput::new("Master password", true, cx));
        window
            .update(cx, |input, window, cx| {
                input.set_value("a💜é".into(), cx);
                assert_eq!(input.display_text(), "••••");
                let mut actual = None;
                assert_eq!(
                    input
                        .text_for_range(0..4, &mut actual, window, cx)
                        .as_deref(),
                    Some("••••")
                );
                input.replace_text_in_range(Some(1..3), "中", window, cx);
                assert_eq!(input.value(), "a中é");
                input.replace_and_mark_text_in_range(Some(1..2), "文", None, window, cx);
                assert!(input.composing());
                input.replace_and_mark_text_in_range(Some(1..2), "💜文", Some(2..3), window, cx);
                assert_eq!(input.selected_range, 5..8);
                input.unmark_text(window, cx);
                input.set_masked(false, cx);
                input.select_all(&SelectAll, window, cx);
                input.copy(&Copy, window, cx);
                assert!(cx.read_from_clipboard().is_none());
                assert_eq!(
                    input
                        .text_for_range(0..5, &mut actual, window, cx)
                        .as_deref(),
                    Some("•••••")
                );
                let before = input.value().to_owned();
                input.replace_text_in_range(None, "\u{b}", window, cx);
                assert_eq!(
                    input.value(),
                    before,
                    "Ctrl+K's control char must not be typed"
                );
                input.set_value(String::new(), cx);
                assert!(!input.composing());
                assert!(input.value().is_empty());
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn pasting_a_secret_keeps_it_exact(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(Palette::fallback(true));
        });
        let (input, cx) = cx.add_window_view(|_, cx| TextInput::new("Password", true, cx));
        for secret in ["pass\tword", "pass\r\nword\n"] {
            cx.update(|window, cx| {
                input.update(cx, |input, cx| {
                    input.set_value(String::new(), cx);
                    cx.write_to_clipboard(ClipboardItem::new_string(secret.into()));
                    input.paste(&Paste, window, cx);
                    assert_eq!(input.value(), secret);
                });
            });
            for masked in [true, false] {
                cx.update(|window, cx| {
                    input.update(cx, |input, cx| input.set_masked(masked, cx));
                    window.draw(cx).clear(cx);
                    assert_eq!(input.read(cx).value(), secret);
                });
            }
        }
    }

    #[gpui_kit::test]
    fn peek_toggles_editable_secrets_only(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            cx.set_global(Palette::fallback(true));
        });
        let (input, cx) = cx.add_window_view(|_, cx| TextInput::new("Password", true, cx));
        let shown = |cx: &mut gpui_kit::VisualTestContext| {
            input.read_with(cx, |input, _| input.display_text())
        };
        input.update(cx, |input, cx| input.set_value("hunter2".into(), cx));
        input.update(cx, |input, _| input.selected_range = 1..3);
        cx.update(|window, cx| window.click("peek", cx));
        assert_eq!(shown(cx), "hunter2");
        assert!(cx.update(|window, cx| input.focus_handle(cx).is_focused(window)));
        assert_eq!(
            input.read_with(cx, |input, _| input.selected_range.clone()),
            1..3
        );
        cx.update(|window, cx| window.press("secondary-shift-h", cx));
        assert_eq!(shown(cx), "•••••••");
        // Holding the chord toggles once, not once per repeat, including X11
        // repeats that arrive as fresh presses.
        let chord = gpui_kit::Keystroke::parse("secondary-shift-h").unwrap();
        for is_held in [false, true, false] {
            cx.simulate_event(KeyDownEvent {
                keystroke: chord.clone(),
                is_held,
                prefer_character_input: false,
            });
        }
        assert_eq!(shown(cx), "hunter2");
        // Any release ends the hold; with Dvorak-QWERTY ⌘ it may not report "h".
        cx.simulate_event(KeyUpEvent {
            keystroke: gpui_kit::Keystroke::parse("d").unwrap(),
        });
        cx.update(|window, cx| window.press("secondary-shift-h", cx));
        assert_eq!(shown(cx), "•••••••");
        // A hold that began in another field never reveals this one.
        let press = |is_held| KeyDownEvent {
            keystroke: chord.clone(),
            is_held,
            prefer_character_input: false,
        };
        let title = cx.new(|cx| TextInput::new("Title", false, cx));
        cx.update(|window, cx| {
            title.update(cx, |title, cx| title.on_key_down(&press(false), window, cx))
        });
        cx.simulate_event(press(false));
        assert_eq!(shown(cx), "•••••••");
        cx.simulate_event(KeyUpEvent {
            keystroke: chord.clone(),
        });
        // A new value hides a shown secret again.
        cx.update(|window, cx| window.press("secondary-shift-h", cx));
        input.update(cx, |input, cx| input.set_value("hunter3".into(), cx));
        assert_eq!(shown(cx), "•••••••");
        // Details owns its read-only secrets and their timed reveal.
        input.update(cx, |input, _| input.read_only());
        cx.update(|window, cx| window.press("secondary-shift-h", cx));
        assert_eq!(shown(cx), "•••••••");
    }
}
