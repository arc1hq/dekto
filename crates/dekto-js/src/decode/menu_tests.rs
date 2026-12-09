//! Menu bar decode: the live bounds of a menu and hostile menus a bundle can send.
#[test]
fn menu_live_bounds_and_hostile_values() -> Result<(), Box<dyn std::error::Error>> {
    use super::{Keys, batch};
    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
        let keys = Keys::new(&ctx)?;
        for (menu, accepted) in [
            ("null", true),
            ("{app_items:[],menus:[]}", true),
            ("{app_items:[{item:17,label:'New',shortcut:{key:'n',mods:['cmd']}}],menus:[{standard:'edit'}]}", true),
            ("{app_items:Array.from({length:1000},(_,item)=>({item,label:'x'})),menus:[]}", true),
            ("{app_items:Array.from({length:1001},(_,item)=>({item,label:'x'})),menus:[]}", false),
            ("{app_items:Array.from({length:10000},(_,item)=>({item,label:'x'})),menus:[]}", false),
            ("{app_items:[],menus:Array.from({length:16},()=>({standard:'edit'}))}", true),
            ("{app_items:[],menus:Array.from({length:17},()=>({standard:'edit'}))}", false),
            ("{app_items:[{item:1,label:'x'.repeat(256)}],menus:[]}", true),
            ("{app_items:[{item:1,label:'x'.repeat(257)}],menus:[]}", false),
            ("{app_items:[{item:1,label:'x'.repeat(1000000)}],menus:[]}", false),
            ("{app_items:[{item:1,label:'x',shortcut:{key:'q',mods:['cmd']}}],menus:[]}", false),
            ("{app_items:[{item:1,label:'x'},{item:1,label:'y'}],menus:[]}", false),
            ("{app_items:[{item:1,label:'x',checked:undefined}],menus:[]}", false),
            ("{app_items:[{role:'stale'}],menus:[]}", false),
            ("{app_items:[{item:9007199254740992,label:'x'}],menus:[]}", false),
            ("(()=>{let item={item:1,label:'x'};for(let depth=0;depth<50;depth++)item={label:'sub',items:[item]};return {app_items:[item],menus:[]}})()", false),
            ("(()=>{let item={label:'cycle',items:[]};item.items.push(item);return {app_items:[item],menus:[]}})()", false),
        ] {
            let source = format!("({{version:{},ops:[{{op:'menu_bar',root:0,menu:{menu}}}]}})", dekto_core::PROTOCOL_VERSION);
            assert_eq!(batch(ctx.eval(source)?, &keys, &dekto_core::FontFamilies::default()).is_ok(), accepted, "{menu}");
        }
        Ok(())
    })
}
