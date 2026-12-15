//! The ops of a batch other than the window-level declarations: the node ops, scroll and
//! focus requests, list rows and selection, split panes, slider and stepper values and text
//! input state.
use super::values::slider_number;
use super::{
    At, Atom, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, boolean, engine,
    fail, id, integer, nonnegative, number, object, u32_integer,
};
use dekto_core::{NodeId, Op, TextSelection, ValueError, editing::Utf16Offset};
use rquickjs::{Object, Value};

// A run of rows: a mounted run of `list_rows` or a range of `set_list_selection`.
scan_list! { row_run { start, count } }

impl Decoder<'_> {
    pub(super) fn op(&mut self, value: Value<'_>) -> Result<Op, DecodeError> {
        // The exact op shapes. Their tag is read through the prototype chain, but each
        // shape then requires `op` as an own key; `append` and `remove` share one, and so
        // do `text` and `append_text`, in `node_text`.
        scan_list! { create_op { op, id, kind } }
        scan_list! { patch_op { op, id, props } }
        scan_list! { child_op { op, parent, child } }
        scan_list! { insert_op { op, parent, child, before } }
        scan_list! { destroy_op { op, id } }
        scan_list! { focus_op { op, id, focused } }

        let object = object(value)?;
        let tag_value = self.get(&object, &self.keys.op)?;
        if !tag_value.is_string() {
            return Err(fail(Reason::Type("string"))).field("op");
        }
        let tag = Persistent::save(
            object.ctx(),
            Atom::from_value(object.ctx().clone(), &tag_value).map_err(engine)?,
        );
        match tag {
            tag if tag == self.keys.create => {
                let object = self.exact_object(object, &create_op::keys(self.keys))?;
                Ok(Op::Create {
                    id: object.required(create_op::field::id, id)?,
                    kind: object.required(create_op::field::kind, |value| self.kind(value))?,
                })
            }
            tag if tag == self.keys.patch => {
                let object = self.exact_object(object, &patch_op::keys(self.keys))?;
                Ok(Op::Patch {
                    id: object.required(patch_op::field::id, id)?,
                    props: object
                        .required(patch_op::field::props, |value| self.props_patch(value))?,
                })
            }
            tag if tag == self.keys.text => {
                let (id, text) = self.node_text(object)?;
                Ok(Op::Text { id, text })
            }
            tag if tag == self.keys.append_text => {
                let (id, text) = self.node_text(object)?;
                Ok(Op::AppendText { id, text })
            }
            tag if tag == self.keys.append => {
                let object = self.exact_object(object, &child_op::keys(self.keys))?;
                Ok(Op::Append {
                    parent: object.required(child_op::field::parent, id)?,
                    child: object.required(child_op::field::child, id)?,
                })
            }
            tag if tag == self.keys.insert => {
                let object = self.exact_object(object, &insert_op::keys(self.keys))?;
                Ok(Op::Insert {
                    parent: object.required(insert_op::field::parent, id)?,
                    child: object.required(insert_op::field::child, id)?,
                    before: object.required(insert_op::field::before, id)?,
                })
            }
            tag if tag == self.keys.remove => {
                let object = self.exact_object(object, &child_op::keys(self.keys))?;
                Ok(Op::Remove {
                    parent: object.required(child_op::field::parent, id)?,
                    child: object.required(child_op::field::child, id)?,
                })
            }
            tag if tag == self.keys.destroy => {
                let object = self.exact_object(object, &destroy_op::keys(self.keys))?;
                Ok(Op::Destroy {
                    id: object.required(destroy_op::field::id, id)?,
                })
            }
            tag if tag == self.keys.menu_bar => self.menu_bar(object),
            tag if tag == self.keys.status_items => self.status_items(object),
            tag if tag == self.keys.window => self.window(object),
            tag if tag == self.keys.open_window => self.open_window(object),
            tag if tag == self.keys.close_window => self.close_window(object),
            tag if tag == self.keys.scroll_list => self.scroll_list(object),
            tag if tag == self.keys.focus => {
                let object = self.exact_object(object, &focus_op::keys(self.keys))?;
                Ok(Op::Focus(dekto_core::FocusRequest {
                    id: object.required(focus_op::field::id, id)?,
                    focused: object.required(focus_op::field::focused, boolean)?,
                }))
            }
            tag if tag == self.keys.list_rows => self.list_rows(object),
            tag if tag == self.keys.set_list_selection => self.list_selection(object),
            tag if tag == self.keys.set_split_pane => self.split_pane_request(object),
            tag if tag == self.keys.set_stepper_value => self.value_request(
                object,
                dekto_core::StepperValueRequest::new,
                Op::SetStepperValue,
            ),
            tag if tag == self.keys.set_slider_value => self.value_request(
                object,
                dekto_core::SliderValueRequest::new,
                Op::SetSliderValue,
            ),
            tag if tag == self.keys.set_input_state => self.input_state(object),
            _ => Err(fail(Reason::UnknownVariant)).field("op"),
        }
    }

    /// Decodes the fields that `text` and `append_text` share: a node and a bounded string.
    fn node_text(&mut self, object: Object<'_>) -> Result<(NodeId, String), DecodeError> {
        scan_list! { text_op { op, id, text } }

        let object = self.exact_object(object, &text_op::keys(self.keys))?;
        Ok((
            object.required(text_op::field::id, id)?,
            object.required(text_op::field::text, |value| self.raw(value))?,
        ))
    }

    /// Decodes `scroll_list`: an identity, exactly one of `index` (with optional
    /// alignment), `offset` or `end: true`, each bounded by the core constructors, and an
    /// optional `animated` beside any of them.
    fn scroll_list(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! {
            scroll_list { op, id, index, view_position, view_offset, offset, end, animated }
        }

        // Exactly one target key; the view keys refine only an index target.
        const TARGETS: Presence = scroll_list::index
            .union(scroll_list::offset)
            .union(scroll_list::end);
        const VIEW: Presence = scroll_list::view_position.union(scroll_list::view_offset);
        let object = self.scanned_object(object, &scroll_list::keys(self.keys))?;
        let present = object.present;
        let target_id = object.required(scroll_list::field::id, id)?;
        let targets = present.intersection(TARGETS);
        if targets.count() != 1 || (targets != scroll_list::index && present.has(VIEW)) {
            return Err(fail(Reason::VariantCount));
        }
        let target = if targets == scroll_list::index {
            let row = object.required(scroll_list::field::index, u32_integer)?;
            let position = object
                .optional(scroll_list::field::view_position, number)?
                .unwrap_or(0.0);
            let offset = object
                .optional(scroll_list::field::view_offset, number)?
                .unwrap_or(0.0);
            let target = dekto_core::IndexTarget::new(row, position, offset)
                .map_err(|error| fail(error.into()));
            let field = match &target {
                Err(DecodeError {
                    reason: Reason::Scroll(dekto_core::ScrollError::Row),
                    ..
                }) => "index",
                Err(DecodeError {
                    reason: Reason::Scroll(dekto_core::ScrollError::ViewPosition),
                    ..
                }) => "view_position",
                _ => "view_offset",
            };
            dekto_core::ScrollTarget::Index(target.field(field)?)
        } else if targets == scroll_list::offset {
            dekto_core::ScrollTarget::Offset(object.required(
                scroll_list::field::offset,
                |value| {
                    dekto_core::ScrollOffset::new(number(value)?)
                        .map_err(|error| fail(error.into()))
                },
            )?)
        } else {
            object.required(scroll_list::field::end, |value| {
                if boolean(value)? {
                    Ok(())
                } else {
                    Err(fail(Reason::VariantCount))
                }
            })?;
            dekto_core::ScrollTarget::End
        };
        let animated = object
            .optional(scroll_list::field::animated, boolean)?
            .unwrap_or(false);
        Ok(Op::ScrollList(dekto_core::ListScroll {
            id: target_id,
            target,
            animated,
        }))
    }

    /// Decodes `list_rows` with required identity, revision, count and mounted runs,
    /// plus optional splices; rejects unknown fields and unbounded collections.
    fn list_rows(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { list_rows { op, id, revision, count, mounted, splices } }

        let object = self.scanned_object(object, &list_rows::keys(self.keys))?;
        let target = object.required(list_rows::field::id, id)?;
        let revision = object.required(list_rows::field::revision, integer)?;
        let count = object.required(list_rows::field::count, |value| {
            let count = u32_integer(value)?;
            if count > dekto_core::MAX_LIST_COUNT {
                return Err(fail(Reason::Range(ValueError::ListRows)));
            }
            Ok(count)
        })?;
        let mounted = object.required(list_rows::field::mounted, |value| {
            let (array, length) = self.array(value, dekto_core::MAX_LIST_RUNS)?;
            let mut mounted = Vec::with_capacity(length);
            for index in 0..length {
                mounted.push(
                    self.element(&array, index)
                        .and_then(|value| self.list_run(value).index(index))?,
                );
            }
            Ok(mounted)
        })?;
        let splices = object
            .optional(list_rows::field::splices, |value| {
                let (array, length) = self.array(value, dekto_core::MAX_LIST_SPLICES)?;
                if length == 0 {
                    return Err(fail(Reason::Range(ValueError::ListRows)));
                }
                let mut splices = Vec::with_capacity(length);
                for index in 0..length {
                    splices.push(
                        self.element(&array, index)
                            .and_then(|value| self.list_splice(value).index(index))?,
                    );
                }
                Ok(splices)
            })?
            .unwrap_or_default();
        dekto_core::ListRowsRequest::new(
            target,
            revision,
            count,
            mounted.into_boxed_slice(),
            splices.into_boxed_slice(),
        )
        .map(|request| Op::ListRows(Box::new(request)))
        .map_err(|error| fail(error.into()))
    }

    fn list_run(&self, value: Value<'_>) -> Result<dekto_core::ListRun, DecodeError> {
        let run = self.exact(value, &row_run::keys(self.keys))?;
        let start = run.required(row_run::field::start, u32_integer)?;
        let count = run.required(row_run::field::count, |value| {
            let count = u32_integer(value)?;
            if count == 0 {
                return Err(fail(Reason::Range(ValueError::ListRows)));
            }
            Ok(count)
        })?;
        Ok(dekto_core::ListRun { start, count })
    }

    fn list_splice(&self, value: Value<'_>) -> Result<dekto_core::ListSplice, DecodeError> {
        scan_list! { list_splice { at, remove, insert } }

        let splice = self.exact(value, &list_splice::keys(self.keys))?;
        Ok(dekto_core::ListSplice {
            at: splice.required(list_splice::field::at, u32_integer)?,
            remove: splice.required(list_splice::field::remove, u32_integer)?,
            insert: splice.required(list_splice::field::insert, u32_integer)?,
        })
    }

    fn list_selection(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { list_selection { op, id, expected_revision, ranges, anchor, cursor } }

        let object = self.scanned_object(object, &list_selection::keys(self.keys))?;
        let target = object.required(list_selection::field::id, id)?;
        let revision = object.required(list_selection::field::expected_revision, integer)?;
        let ranges = object.required(list_selection::field::ranges, |value| {
            let (array, length) = self.array(value, dekto_core::MAX_SELECTION_RANGES)?;
            let mut ranges = Vec::with_capacity(length);
            let mut previous_end = None;
            for index in 0..length {
                let range = self
                    .element(&array, index)
                    .and_then(|value| self.selection_range(value, previous_end).index(index))?;
                previous_end = Some(u64::from(range.start) + u64::from(range.count));
                ranges.push(range);
            }
            Ok(ranges)
        })?;
        let anchor = object.optional(list_selection::field::anchor, u32_integer)?;
        let cursor = object.optional(list_selection::field::cursor, u32_integer)?;
        dekto_core::ListSelectionRequest::new(
            target,
            revision,
            ranges.into_boxed_slice(),
            anchor,
            cursor,
        )
        .map(|request| Op::SetListSelection(Box::new(request)))
        .map_err(|error| fail(error.into()))
    }

    /// Decodes a range that must leave a gap after `previous_end`, the end of the range
    /// before it.
    fn selection_range(
        &self,
        value: Value<'_>,
        previous_end: Option<u64>,
    ) -> Result<dekto_core::SelectionRange, DecodeError> {
        let range = self.exact(value, &row_run::keys(self.keys))?;
        let start = range.required(row_run::field::start, u32_integer)?;
        let count = range.required(row_run::field::count, u32_integer)?;
        if count == 0 || previous_end.is_some_and(|end| u64::from(start) <= end) {
            return Err(fail(Reason::Range(ValueError::ListSelection)));
        }
        Ok(dekto_core::SelectionRange { start, count })
    }

    fn split_pane_request(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { split_pane_request { op, id, size, collapsed } }

        let object = self.scanned_object(object, &split_pane_request::keys(self.keys))?;
        object.require(split_pane_request::field::id)?;
        let target = object.required(split_pane_request::field::id, id)?;
        let size = object.optional(split_pane_request::field::size, nonnegative)?;
        let collapsed = object.optional(split_pane_request::field::collapsed, boolean)?;
        dekto_core::SplitPaneRequest::new(target, size, collapsed)
            .map(Op::SetSplitPane)
            .map_err(|error| fail(error.into()))
    }

    /// Decodes `set_slider_value` or `set_stepper_value`, which share one shape: every
    /// key is checked present, in list order, before any is read; `request` builds and
    /// bounds the request and `op` wraps it.
    fn value_request<R>(
        &self,
        object: Object<'_>,
        request: impl FnOnce(NodeId, u64, f64) -> Result<R, ValueError>,
        op: impl FnOnce(Box<R>) -> Op,
    ) -> Result<Op, DecodeError> {
        scan_list! { value_request { op, id, expected_revision, value } }

        let object = self.scanned_object(object, &value_request::keys(self.keys))?;
        for field in [
            value_request::field::id,
            value_request::field::expected_revision,
            value_request::field::value,
        ] {
            object.require(field)?;
        }
        let target = object.required(value_request::field::id, id)?;
        let revision = object.required(value_request::field::expected_revision, integer)?;
        let value = object.required(value_request::field::value, slider_number)?;
        request(target, revision, value)
            .map(|request| op(Box::new(request)))
            .map_err(|error| fail(error.into()))
    }

    fn input_state(&mut self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { input_state { op, id, expected_revision, text, selection } }

        let object = self.scanned_object(object, &input_state::keys(self.keys))?;
        object.require(input_state::field::id)?;
        object.require(input_state::field::expected_revision)?;
        let target = object.required(input_state::field::id, id)?;
        let expected_revision = object.required(input_state::field::expected_revision, integer)?;
        let text = object.optional(input_state::field::text, |value| self.raw(value))?;
        let selection = object.optional(input_state::field::selection, |value| {
            self.text_selection(value)
        })?;
        dekto_core::InputStateRequest::new(target, expected_revision, text, selection)
            .map(Op::SetInputState)
            .map_err(|error| fail(error.into()))
    }

    fn text_selection(&self, value: Value<'_>) -> Result<TextSelection, DecodeError> {
        scan_list! { text_selection { anchor, head } }

        let object = self.exact(value, &text_selection::keys(self.keys))?;
        let offset = |value| -> Result<Utf16Offset, DecodeError> {
            usize::try_from(integer(value)?)
                .map(Utf16Offset)
                .map_err(|_| fail(Reason::Integer))
        };
        Ok(TextSelection {
            anchor: object.required(text_selection::field::anchor, offset)?,
            head: object.required(text_selection::field::head, offset)?,
        })
    }
}
