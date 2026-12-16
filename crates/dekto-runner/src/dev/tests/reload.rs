//! `Reload` in the `Develop` menu (HOT-1): a line to the CLI whatever the session does, and
//! the load that the CLI answers it with.
use super::*;

const RELOAD: &str = r#"{"type":"reload"}"#;

/// A menu bar whose one command has Cmd-R and says so when it is chosen.
const OWN_CMD_R: &str = r"
    __dekto.listen({
        event(event) { if (event.kind === 'menu_select') console.log('mail ' + event.item); },
        fatal() {},
    });
    __dekto.commit({version:__dekto.startup.version,ops:[{
        op:'menu_bar', root:0, menu:{app_items:[],menus:[{label:'Mail',items:[
            {item:7,label:'Refresh mail',shortcut:{key:'r',mods:['cmd']}},
        ]}]},
    }]});";

impl Dev {
    /// How many times the CLI was asked to load the app again.
    fn reloads(&self) -> usize {
        let lines = self.lines.lock().unwrap();
        lines.iter().filter(|line| *line == RELOAD).count()
    }

    /// Presses Cmd-R, then chooses the item, and waits for the line of each.
    fn asks_both_ways(&mut self) {
        let before = self.reloads();
        assert_eq!(self.native.press_shortcut("cmd-r"), ["Reload"]);
        self.until(|dev| dev.reloads() == before + 1);
        assert!(self.native.choose_menu_item("Reload"));
        self.until(|dev| dev.reloads() == before + 2);
    }
}

#[test]
fn reload_is_a_line_to_the_cli_in_every_state_of_the_session() -> TestResult {
    let mut dev = Dev::start()?;
    // The window is empty: no load has come.
    dev.asks_both_ways();
    dev.load(1, "console.log('runs');");
    dev.until_read("runs");
    dev.asks_both_ways();
    dev.load(2, "throw new Error('gone');");
    dev.until_read("gone");
    dev.asks_both_ways();
    dev.send(r#"{"type":"quit"}"#);
    assert_eq!(dev.quits(), [Outcome::Success]);
    // The window closed and the process ends, so there is nobody to ask.
    dev.native.press_shortcut("cmd-r");
    let output = dev.output();
    assert_eq!(output.last().map(String::as_str), Some(BYE));
    Ok(())
}

#[test]
fn reload_asks_while_js_is_blocked_and_the_load_interrupts_it() -> TestResult {
    let mut dev = Dev::start()?;
    dev.load(
        1,
        "setTimeout(() => { console.log('hangs'); while (true) {} }, 0);",
    );
    dev.until_read("hangs");
    dev.asks_both_ways();
    // What the CLI answers with: the session that runs needs no word from its JS to go.
    dev.load(2, "console.log('again');");
    dev.until_read("again");
    dev.asks_both_ways();
    // One that blocks before its script ends, which says no `loaded`.
    dev.load(3, "console.log('stuck'); while (true) {}");
    dev.until_read("stuck");
    dev.asks_both_ways();
    dev.load(4, "console.log('free');");
    dev.until_read("free");
    dev.send(r#"{"type":"quit"}"#);
    assert_eq!(dev.quits(), [Outcome::Success]);
    Ok(())
}

#[test]
fn the_app_s_own_cmd_r_goes_to_the_app_and_waits_there_while_its_js_is_blocked() -> TestResult {
    let mut dev = Dev::start()?;
    dev.load(1, OWN_CMD_R);
    dev.until_read(r#""type":"applied","session":1"#);
    dev.native.advance_clock(250);
    assert_eq!(dev.native.press_shortcut("cmd-r"), ["Refresh mail"]);
    dev.until_read("mail 7");
    assert_eq!(dev.reloads(), 0);
    assert!(dev.native.choose_menu_item("Reload"));
    dev.until(|dev| dev.reloads() == 1);
    // The same menu, and JS that never takes the press.
    dev.load(
        2,
        &format!("{OWN_CMD_R}console.log('stuck'); while (true) {{}}"),
    );
    dev.until_read("stuck");
    dev.until_read(r#""type":"applied","session":2"#);
    dev.native.advance_clock(250);
    assert_eq!(dev.native.press_shortcut("cmd-r"), ["Refresh mail"]);
    assert!(dev.native.choose_menu_item("Reload"));
    dev.until(|dev| dev.reloads() == 2);
    // The next session declares no menu, so the key is the item's again.
    dev.load(
        3,
        "__dekto.commit({version:__dekto.startup.version,ops:[]});",
    );
    dev.until_read(r#""type":"applied","session":3"#);
    dev.native.advance_clock(250);
    dev.asks_both_ways();
    dev.send(r#"{"type":"quit"}"#);
    assert_eq!(dev.quits(), [Outcome::Success]);
    let output = dev.output();
    let count = |text: &str| output.iter().filter(|line| line.contains(text)).count();
    assert_eq!(count("mail 7"), 1);
    // Four times `Reload`: neither press that went to the app's item wrote a line.
    assert_eq!(count(RELOAD), 4);
    Ok(())
}
