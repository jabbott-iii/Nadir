// Copyright 2026 Joseph Anthony Abbott III
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! A text field's editing: the keys and text typed, applied to its text at
//! its caret.

use nadir_core::Key;
use nadir_input::UiEvent;

/// What editing did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Edited {
    /// Whether the text changed.
    pub(crate) changed: bool,
    /// Whether editing ended: Enter, Escape, or the window losing the
    /// focus.
    pub(crate) ended: bool,
}

/// Applies `events` to `text`, whose caret is at byte `caret`, in order,
/// until one ends the editing:
///
/// - a character typed goes in at the caret, unless the text has
///   `max_chars` characters already, or it is a control character;
/// - Backspace takes away the character before the caret, and Delete the
///   one after it; the arrows move the caret a character, and Home and End
///   to the text's ends; a key's repeats do as its press;
/// - Enter, the keypad's Enter or Escape ends the editing, as the window
///   losing the focus does; the events after it are left.
///
/// A caret past the text's end, or inside a character, goes back to the
/// character's start first.
pub(crate) fn edit(
    text: &mut String,
    caret: &mut usize,
    max_chars: usize,
    events: &[UiEvent],
) -> Edited {
    let mut edited = Edited::default();
    *caret = (*caret).min(text.len());
    while !text.is_char_boundary(*caret) {
        *caret -= 1;
    }
    for event in events {
        match *event {
            UiEvent::Text(character) => {
                if !character.is_control() && text.chars().count() < max_chars {
                    text.insert(*caret, character);
                    *caret += character.len_utf8();
                    edited.changed = true;
                }
            }
            UiEvent::Key {
                key, pressed: true, ..
            } => match key {
                Key::Backspace => {
                    if let Some(before) = text[..*caret].chars().next_back() {
                        *caret -= before.len_utf8();
                        text.remove(*caret);
                        edited.changed = true;
                    }
                }
                Key::Delete => {
                    if *caret < text.len() {
                        text.remove(*caret);
                        edited.changed = true;
                    }
                }
                Key::Left => {
                    if let Some(before) = text[..*caret].chars().next_back() {
                        *caret -= before.len_utf8();
                    }
                }
                Key::Right => {
                    if let Some(after) = text[*caret..].chars().next() {
                        *caret += after.len_utf8();
                    }
                }
                Key::Home => *caret = 0,
                Key::End => *caret = text.len(),
                Key::Enter | Key::NumpadEnter | Key::Escape => {
                    edited.ended = true;
                    return edited;
                }
                _ => {}
            },
            UiEvent::FocusLost => {
                edited.ended = true;
                return edited;
            }
            UiEvent::Key { .. }
            | UiEvent::PointerMoved(_)
            | UiEvent::Button { .. }
            | UiEvent::Wheel(_) => {}
        }
    }
    edited
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key) -> UiEvent {
        UiEvent::Key {
            key,
            pressed: true,
            repeat: false,
        }
    }

    fn edited(
        start: &str,
        caret: usize,
        max: usize,
        events: &[UiEvent],
    ) -> (String, usize, Edited) {
        let mut text = String::from(start);
        let mut at = caret;
        let edited = edit(&mut text, &mut at, max, events);
        (text, at, edited)
    }

    const CHANGED: Edited = Edited {
        changed: true,
        ended: false,
    };

    #[test]
    fn typed_characters_go_in_at_the_caret() {
        let events = [UiEvent::Text('é'), UiEvent::Text('x')];
        assert_eq!(edited("ab", 1, 10, &events), ("aéxb".into(), 4, CHANGED));
    }

    #[test]
    fn control_characters_and_characters_past_the_limit_are_left_out() {
        let events = [
            UiEvent::Text('\u{7}'),
            UiEvent::Text('c'),
            UiEvent::Text('d'),
        ];
        assert_eq!(edited("ab", 2, 3, &events), ("abc".into(), 3, CHANGED));
        assert_eq!(
            edited("abc", 3, 3, &events),
            ("abc".into(), 3, Edited::default())
        );
        assert_eq!(edited("", 0, 0, &events), ("".into(), 0, Edited::default()));
    }

    #[test]
    fn backspace_and_delete_take_a_whole_character_and_stop_at_the_ends() {
        let back = [press(Key::Backspace)];
        let delete = [press(Key::Delete)];
        assert_eq!(edited("aéb", 3, 10, &back), ("ab".into(), 1, CHANGED));
        assert_eq!(edited("aéb", 1, 10, &delete), ("ab".into(), 1, CHANGED));
        assert_eq!(
            edited("ab", 0, 10, &back),
            ("ab".into(), 0, Edited::default())
        );
        assert_eq!(
            edited("ab", 2, 10, &delete),
            ("ab".into(), 2, Edited::default())
        );
    }

    #[test]
    fn the_arrows_home_and_end_move_the_caret_and_repeats_act_as_presses() {
        let repeat = UiEvent::Key {
            key: Key::Left,
            pressed: true,
            repeat: true,
        };
        assert_eq!(edited("aéb", 4, 10, &[press(Key::Left), repeat]).1, 1);
        assert_eq!(edited("aéb", 1, 10, &[press(Key::Right)]).1, 3);
        assert_eq!(edited("ab", 0, 10, &[press(Key::Left)]).1, 0);
        assert_eq!(edited("ab", 2, 10, &[press(Key::Right)]).1, 2);
        assert_eq!(edited("ab", 1, 10, &[press(Key::Home)]).1, 0);
        assert_eq!(edited("ab", 1, 10, &[press(Key::End)]).1, 2);
    }

    #[test]
    fn releases_and_the_mouse_change_nothing() {
        let events = [
            UiEvent::Key {
                key: Key::Backspace,
                pressed: false,
                repeat: false,
            },
            UiEvent::PointerMoved(nadir_core::Vec2::ONE),
            UiEvent::Wheel(nadir_core::Vec2::ONE),
        ];
        assert_eq!(
            edited("ab", 2, 10, &events),
            ("ab".into(), 2, Edited::default())
        );
    }

    #[test]
    fn enter_escape_and_a_lost_focus_end_editing_and_leave_what_follows() {
        let ended = |changed| Edited {
            changed,
            ended: true,
        };
        for end in [
            press(Key::Enter),
            press(Key::NumpadEnter),
            press(Key::Escape),
            UiEvent::FocusLost,
        ] {
            let events = [UiEvent::Text('x'), end, UiEvent::Text('y')];
            assert_eq!(edited("", 0, 10, &events), ("x".into(), 1, ended(true)));
        }
        assert_eq!(
            edited("a", 1, 10, &[press(Key::Escape)]),
            ("a".into(), 1, ended(false))
        );
    }

    #[test]
    fn a_caret_past_the_end_or_inside_a_character_moves_back_first() {
        assert_eq!(edited("ab", 9, 10, &[UiEvent::Text('c')]).0, "abc");
        // Byte 2 is inside the é of "aéb".
        assert_eq!(edited("aéb", 2, 10, &[UiEvent::Text('c')]).0, "acéb");
    }
}
