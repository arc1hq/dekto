/// Defines `key` as an own enumerable, writable and configurable data property, the shape an
/// object literal gives. Define semantics never consult the prototype chain, so an inherited
/// setter or proxy cannot run, throw, swallow the value or replace it.
pub(crate) fn define_own<'js, K: rquickjs::IntoAtom<'js>, V: rquickjs::IntoJs<'js>>(
    object: &super::Object<'js>,
    key: K,
    value: V,
) -> rquickjs::Result<()> {
    object.prop(
        key,
        rquickjs::object::Property::from(value)
            .writable()
            .enumerable()
            .configurable(),
    )
}
