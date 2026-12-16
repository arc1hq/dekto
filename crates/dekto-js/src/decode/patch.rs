//! A props patch: each key `"keep"`, `"reset"` or `{set}`, read only when present,
//! with the slider, stepper, image, input and layer groups allocated only when one
//! changes.
use super::kind_props::focusable;
use super::values::{number_of_lines, slider_number, slider_step};
use super::{
    At, Atom, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, Scanned, boolean,
    fail, integer, props_patch, text, true_only, variant,
};
use dekto_core::{Layer, Patch, PropsPatch, Scroll, TextInputPatch};
use rquickjs::Value;

impl Decoder<'_> {
    fn patch<T>(
        &mut self,
        value: Value<'_>,
        decode: impl FnOnce(&mut Self, Value<'_>) -> Result<T, DecodeError>,
    ) -> Result<Patch<T>, DecodeError> {
        scan_list! { patch_set { set } }

        if value.is_string() {
            return match text(value, 32)?.as_str() {
                "keep" => Ok(Patch::Keep),
                "reset" => Ok(Patch::Reset),
                _ => Err(fail(Reason::UnknownVariant)),
            };
        }
        let object = self.exact(value, &patch_set::keys(self.keys))?;
        Ok(Patch::Set(
            object.required(patch_set::field::set, |value| decode(self, value))?,
        ))
    }

    /// `None` without reading when the object lacks `field`; otherwise the `"keep"`,
    /// `"reset"` or `{set}` patch at `field`, with `decode` reading the set value. Like
    /// `Scanned::optional` it writes no default and is inlined always, so an absent key
    /// costs neither a call nor a store.
    #[expect(
        clippy::inline_always,
        reason = "keeps the absent-key test at each call site"
    )]
    #[inline(always)]
    pub(super) fn patch_field<T>(
        &mut self,
        object: &Scanned<'_, '_>,
        field: Field,
        decode: impl FnOnce(&mut Self, Value<'_>) -> Result<T, DecodeError>,
    ) -> Result<Option<Patch<T>>, DecodeError> {
        if object.present.lacks(field.bit) {
            return Ok(None);
        }
        self.patch(object.value(field)?, decode)
            .field(field.name)
            .map(Some)
    }

    pub(super) fn props_patch(&mut self, value: Value<'_>) -> Result<PropsPatch, DecodeError> {
        let object = self.scanned(value, &props_patch::keys(self.keys))?;
        let mut result = self.common_props_patch(&object)?;
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::window_drag, |_, value| {
                true_only(value)
            })?
        {
            result.window_drag = patch;
        }
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::focus_ring, |_, value| {
                true_only(value)
            })?
        {
            result.focus_ring = patch;
        }
        let stepper = dekto_core::StepperPatch {
            date: self
                .patch_field(&object, props_patch::field::date, Decoder::date_mode)?
                .unwrap_or_default(),
            wraps: self
                .patch_field(&object, props_patch::field::wraps, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
            autorepeat: self
                .patch_field(&object, props_patch::field::autorepeat, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
        };
        let (slider_value, input_value) =
            self.number_or_text_patch(&object, props_patch::field::value)?;
        let (slider_default, input_default) =
            self.number_or_text_patch(&object, props_patch::field::default_value)?;
        result.slider = self.slider_patch(&object, slider_value, slider_default)?;
        result.input = self.input_patch(&object, input_value, input_default)?;
        if !stepper.is_keep() {
            result.slider.get_or_insert_with(Box::default).stepper = Some(Box::new(stepper));
        }
        result.image = self.image_patch(&object)?;
        result.layer = self.layer_patch(&object)?;
        if let Some(patch) = self.patch_field(
            &object,
            props_patch::field::focus_group,
            |decoder, value| decoder.focus_group(value),
        )? {
            result.focus_group = patch;
        }
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::drop, |decoder, value| {
                decoder.drop(value)
            })?
        {
            result.drop = patch;
        }
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::drop_style, |decoder, value| {
                decoder.overlay(value)
            })?
        {
            result.drop_style = patch;
        }
        if let Some(patch) = self.patch_field(
            &object,
            props_patch::field::selected_style,
            |decoder, value| decoder.overlay(value),
        )? {
            result.selected_style = patch;
        }
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::number_of_lines, |_, value| {
                number_of_lines(value)
            })?
        {
            result.number_of_lines = patch;
        }
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::ellipsize_mode, |_, value| {
                variant::<dekto_core::EllipsizeMode, 32>(value)
            })?
        {
            result.ellipsize_mode = patch;
        }
        self.view_declarations_patch(&object, &mut result)?;
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::context_menu, |_, value| {
                boolean(value)
            })?
        {
            result.context_menu = patch;
        }
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::selectable, |_, value| {
                boolean(value)
            })?
        {
            result.selectable = patch;
        }
        Ok(result)
    }

    /// The `layer` patch. Explicit "keep" means no change and allocates nothing, as the
    /// serde wire normalises it.
    fn layer_patch(
        &mut self,
        object: &Scanned<'_, '_>,
    ) -> Result<Option<Box<Patch<Layer>>>, DecodeError> {
        let update = self.patch_field(object, props_patch::field::layer, |decoder, value| {
            decoder.layer(value)
        })?;
        Ok(update.filter(|update| *update != Patch::Keep).map(Box::new))
    }

    fn common_props_patch(&mut self, object: &Scanned<'_, '_>) -> Result<PropsPatch, DecodeError> {
        let mut result = PropsPatch::default();
        if let Some(patch) =
            self.patch_field(object, props_patch::field::style, |decoder, value| {
                decoder.style(value).map(Into::into)
            })?
        {
            result.style = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::hover_style, |decoder, value| {
                decoder.overlay(value)
            })?
        {
            result.hover_style = patch;
        }
        if let Some(patch) = self.patch_field(
            object,
            props_patch::field::pressed_style,
            |decoder, value| decoder.overlay(value),
        )? {
            result.pressed_style = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::press, |_, value| boolean(value))?
        {
            result.press = patch;
        }
        if let Some(patch) = self.patch_field(object, props_patch::field::hidden, |_, value| {
            boolean(value)
        })? {
            result.hidden = patch;
        }
        if let Some(update) =
            self.patch_field(object, props_patch::field::list, |decoder, value| {
                decoder.list(value)
            })?
        {
            result.list = match update {
                Patch::Keep => None,
                Patch::Reset => Some(Box::new(Patch::Reset)),
                Patch::Set(config) => Some(Box::new(Patch::Set(*config))),
            };
        }
        if let Some(patch) = self.patch_field(object, props_patch::field::scroll, |_, value| {
            variant::<Scroll, 32>(value)
        })? {
            result.scroll = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::focus_style, |decoder, value| {
                decoder.overlay(value)
            })?
        {
            result.focus_style = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::focusable, |_, value| {
                focusable(value)
            })?
        {
            result.focusable = patch;
        }
        if let Some(update) = self.patch_field(
            object,
            props_patch::field::accessibility,
            Decoder::accessibility,
        )? {
            // Explicit "keep" means no change; normalise as the serde wire does.
            result.accessibility = (update != Patch::Keep).then(|| Box::new(update));
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::animating, |_, value| {
                boolean(value)
            })?
        {
            result.animating = patch;
        }
        if let Some(patch) = self.patch_field(
            object,
            props_patch::field::inactive_style,
            |decoder, value| decoder.overlay(value),
        )? {
            result.inactive_style = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::layout_change, |_, value| {
                boolean(value)
            })?
        {
            result.layout_change = patch;
        }
        Ok(result)
    }

    /// The numeric fields of a props patch, with the `value` and `default_value`
    /// numbers `number_or_text_patch` read, or `None` when nothing changes.
    fn slider_patch(
        &mut self,
        object: &Scanned<'_, '_>,
        value: Patch<f64>,
        default_value: Patch<f64>,
    ) -> Result<Option<Box<dekto_core::SliderPatch>>, DecodeError> {
        let mut slider = dekto_core::SliderPatch {
            value,
            default_value,
            ..dekto_core::SliderPatch::default()
        };
        if let Some(patch) = self.patch_field(object, props_patch::field::min, |_, value| {
            slider_number(value)
        })? {
            slider.min = patch;
        }
        if let Some(patch) = self.patch_field(object, props_patch::field::max, |_, value| {
            slider_number(value)
        })? {
            slider.max = patch;
        }
        if let Some(patch) = self.patch_field(object, props_patch::field::step, |_, value| {
            slider_step(value)
        })? {
            slider.step = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::disabled, |_, value| {
                boolean(value)
            })?
        {
            slider.disabled = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::value_change, |_, value| {
                boolean(value)
            })?
        {
            slider.value_change = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::slide, |_, value| boolean(value))?
        {
            slider.slide = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::track_color, |decoder, value| {
                decoder.color_value(value)
            })?
        {
            slider.track_color = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::fill_color, |decoder, value| {
                decoder.color_value(value)
            })?
        {
            slider.fill_color = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::thumb_color, |decoder, value| {
                decoder.color_value(value)
            })?
        {
            slider.thumb_color = patch;
        }
        Ok((!slider.is_keep()).then(|| Box::new(slider)))
    }

    /// `value` or `default_value`, which a slider, a stepper and a text input share: a
    /// number patches the numeric control and a string the input. `"reset"` resets
    /// only the input's, as the serde wire reads it.
    fn number_or_text_patch(
        &mut self,
        object: &Scanned<'_, '_>,
        field: Field,
    ) -> Result<(Patch<f64>, Patch<String>), DecodeError> {
        let update = self.patch_field(object, field, |decoder, value| {
            if value.is_number() {
                Ok(NumberOrText::Number(slider_number(value)?))
            } else {
                decoder.raw(value).map(NumberOrText::Text)
            }
        })?;
        Ok(match update {
            None | Some(Patch::Keep) => (Patch::Keep, Patch::Keep),
            Some(Patch::Reset) => (Patch::Keep, Patch::Reset),
            Some(Patch::Set(NumberOrText::Number(number))) => (Patch::Set(number), Patch::Keep),
            Some(Patch::Set(NumberOrText::Text(text))) => (Patch::Keep, Patch::Set(text)),
        })
    }

    fn image_patch(
        &mut self,
        object: &Scanned<'_, '_>,
    ) -> Result<Option<Box<dekto_core::ImagePatch>>, DecodeError> {
        let image = dekto_core::ImagePatch {
            source: self
                .patch_field(object, props_patch::field::source, |decoder, value| {
                    decoder.image_source(value)
                })?
                .unwrap_or_default(),
            resize_mode: self
                .patch_field(object, props_patch::field::resize_mode, |_, value| {
                    variant::<dekto_core::ResizeMode, 16>(value)
                })?
                .unwrap_or_default(),
            load_start: self
                .patch_field(object, props_patch::field::load_start, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
            load: self
                .patch_field(object, props_patch::field::load, |_, value| boolean(value))?
                .unwrap_or_default(),
            error: self
                .patch_field(object, props_patch::field::error, |_, value| boolean(value))?
                .unwrap_or_default(),
        };
        Ok((!image.is_keep()).then(|| Box::new(image)))
    }

    /// Decodes the flat input-only fields of a props patch into the boxed group, with
    /// the `value` and `default_value` strings `number_or_text_patch` read, or `None`
    /// when nothing changes. Allocates only when one is present.
    fn input_patch(
        &mut self,
        object: &Scanned<'_, '_>,
        value: Patch<String>,
        default_value: Patch<String>,
    ) -> Result<Option<Box<TextInputPatch>>, DecodeError> {
        const INPUT_KEYS: Presence = props_patch::placeholder
            .union(props_patch::editable)
            .union(props_patch::secure)
            .union(props_patch::frame)
            .union(props_patch::max_length_utf16)
            .union(props_patch::change_text)
            .union(props_patch::submit)
            .union(props_patch::multiline)
            .union(props_patch::combobox);
        if object.present.lacks(INPUT_KEYS)
            && matches!(value, Patch::Keep)
            && matches!(default_value, Patch::Keep)
        {
            return Ok(None);
        }
        let result = TextInputPatch {
            value,
            default_value,
            placeholder: self
                .patch_field(object, props_patch::field::placeholder, Decoder::raw)?
                .unwrap_or_default(),
            editable: self
                .patch_field(object, props_patch::field::editable, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
            secure: self
                .patch_field(object, props_patch::field::secure, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
            frame: self
                .patch_field(object, props_patch::field::frame, |_, value| boolean(value))?
                .unwrap_or_default(),
            max_length_utf16: self
                .patch_field(object, props_patch::field::max_length_utf16, |_, value| {
                    usize::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
                })?
                .unwrap_or_default(),
            change_text: self
                .patch_field(object, props_patch::field::change_text, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
            submit: self
                .patch_field(object, props_patch::field::submit, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
            multiline: self
                .patch_field(object, props_patch::field::multiline, Decoder::multiline)?
                .unwrap_or_default(),
            combobox: self
                .patch_field(object, props_patch::field::combobox, Decoder::combobox)?
                .unwrap_or_default(),
        };
        // Explicit "keep" fields mean no change; normalise as the serde wire does.
        Ok((!result.is_keep()).then(|| Box::new(result)))
    }
}

/// A `value` or `default_value` patch's set value: a number for a slider or stepper,
/// a string for a text input.
enum NumberOrText {
    Text(String),
    Number(f64),
}
