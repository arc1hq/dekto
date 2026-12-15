//! Random focus, key, commit, session and window events over two windows: whatever comes
//! in whatever order, the system's count is 0 or 1 at every call (the recorder fails at
//! any other), and after each event the protection is held exactly when a key window of a
//! running session has an editable password field focused.
use super::*;
use crate::tests::random::Random;
use crate::tests::support::Events;
use gpui::Modifiers;
use std::collections::HashMap;

const SEEDS: u64 = 24;
const STEPS: u32 = 300;
const FIELDS: [u64; 2] = [PASSWORD, PLAIN];
const NODES: [u64; 3] = [PASSWORD, PLAIN, CONTROL];

/// What the test last declared about one text field.
#[derive(Clone, Copy)]
struct Declared {
    secure: bool,
    editable: bool,
}

/// A window this test opened beside the main one.
#[derive(Clone, Copy)]
struct Beside {
    root: u64,
    /// The offset of its form's node numbers.
    offset: u64,
}

struct App {
    stage: Stage,
    recorder: Rc<Recorder>,
    random: Random,
    /// Whether the session shown has neither failed, stopped nor been replaced.
    running: bool,
    beside: Option<Beside>,
    /// The windows opened beside the main one in this session, which number the next.
    opened: u64,
    declared: HashMap<u64, Declared>,
    detached: Vec<u64>,
}

impl App {
    fn open(seed: u64) -> Result<Self, Box<dyn Error>> {
        let mut app = TestAppContext::single();
        let recorder = Recorder::install(&mut app);
        let mut this = Self {
            stage: Stage::open_in(app)?,
            recorder,
            random: Random(seed),
            running: true,
            beside: None,
            opened: 0,
            declared: HashMap::new(),
            detached: Vec::new(),
        };
        this.mount();
        Ok(this)
    }

    /// Commits the main window's form to a session that has none.
    fn mount(&mut self) {
        self.declare(0);
        self.stage.commit(form());
    }

    /// Records what [`form_in`] declares at `offset`.
    fn declare(&mut self, offset: u64) {
        for (node, secure) in [(PASSWORD, true), (PLAIN, false)] {
            let editable = true;
            self.declared
                .insert(offset + node, Declared { secure, editable });
        }
    }

    /// The main window, for one use: a replaced surface must be found dropped.
    fn main(&mut self) -> TestWindow {
        let surface = self.stage.surface();
        TestWindow::from_parts(surface, self.stage.cx.clone(), Events::default())
    }

    fn windows(&mut self) -> Vec<TestWindow> {
        let mut main = self.main();
        let beside = self.beside.map(|beside| main.beside(beside.root));
        std::iter::once(main).chain(beside).collect()
    }

    /// One of the open windows.
    fn window(&mut self) -> TestWindow {
        let mut windows = self.windows();
        let index = self.random.below(u32::try_from(windows.len()).unwrap());
        windows.swap_remove(index as usize)
    }

    /// One of `nodes` in one of the open windows.
    fn node(&mut self, nodes: &[u64]) -> u64 {
        let node = nodes[self.random.below(u32::try_from(nodes.len()).unwrap()) as usize];
        match self.beside {
            Some(beside) if self.random.below(2) == 0 => beside.offset + node,
            _ => node,
        }
    }

    /// An op that may start or end the need for the protection.
    fn op(&mut self) -> Op {
        let on = self.random.below(4) > 0;
        match self.random.below(6) {
            0 | 1 => focus(self.node(&NODES), on),
            2 => {
                let node = self.node(&FIELDS);
                self.declared.get_mut(&node).unwrap().secure = on;
                secure(node, on)
            }
            3 => {
                let node = self.node(&FIELDS);
                self.declared.get_mut(&node).unwrap().editable = on;
                editable(node, on)
            }
            4 => hide(self.node(&[PASSWORD, PLAIN, FORM]), !on),
            _ => {
                // `FORM` is a multiple of `BESIDE`, so a field's form is the next one below it.
                let form = |node: u64| node / BESIDE * BESIDE;
                if let Some(node) = self.detached.pop() {
                    append(form(node), node)
                } else {
                    let node = self.node(&FIELDS);
                    self.detached.push(node);
                    remove(form(node), node)
                }
            }
        }
    }

    fn open_or_close_beside(&mut self) {
        let Some(Beside { root, offset }) = self.beside else {
            self.opened += 1;
            let beside = Beside {
                root: self.opened,
                offset: self.opened * BESIDE,
            };
            self.beside = Some(beside);
            self.declare(beside.offset);
            self.stage.commit(form_beside(beside.root, beside.offset));
            return;
        };
        if self.random.below(2) == 0 {
            // By the system, with its surface alive until after the close.
            let mut window = self.main().beside(root);
            window.cx.update(|window, _| window.remove_window());
            self.stage.park();
        } else {
            let mut ops: Vec<Op> = self
                .detached
                .iter()
                .filter(|node| **node > offset + FORM)
                .map(|node| append(offset + FORM, *node))
                .collect();
            ops.extend(close_beside(root, offset));
            self.stage.commit(ops);
        }
        self.detached.retain(|node| *node < offset + FORM);
        self.beside = None;
    }

    fn replace(&mut self) -> TestResult {
        self.stage.replace_now()?;
        (self.running, self.beside, self.opened) = (false, None, 0);
        assert!(!self.recorder.on.get(), "a replaced session");
        // Its last frame still takes keys.
        self.stage.cx.simulate_keystrokes("tab tab");
        self.stage.park();
        assert!(!self.recorder.on.get(), "a replaced session's frame");
        self.declared.clear();
        self.detached.clear();
        self.mount();
        self.stage.show();
        self.running = true;
        Ok(())
    }

    fn step(&mut self) -> TestResult {
        // A session that ended stays for a few events: its last frame still takes input.
        if !self.running && self.random.below(6) == 0 {
            self.replace()?;
        }
        match self.random.below(30) {
            0..=8 if self.running => {
                let ops = (0..=self.random.below(3)).map(|_| self.op()).collect();
                self.stage.commit(ops);
            }
            9 | 10 if self.running => self.open_or_close_beside(),
            11 if self.running => {
                let ops = vec![focus(self.node(&NODES), true), refused()];
                self.stage.commit(ops);
                self.running = false;
            }
            12 if self.running => {
                self.main()
                    .handler(|surface, _, cx| surface.show_stopped(cx));
                self.running = false;
            }
            13 => self.replace()?,
            14 => deactivate(&mut self.window()),
            15..=18 => self.window().activate(),
            19 => self.window().key("tab"),
            20 => self.window().key_with("tab", Modifiers::shift()),
            21 => self.window().cx.simulate_input("x"),
            22 => self.window().click(ON_PLAIN),
            _ => self.window().click(ON_PASSWORD),
        }
        self.stage.park();
        Ok(())
    }

    /// The window that should have the protection now, from what GPUI says is key, what
    /// the test declared and which node has focus.
    fn holder(&mut self) -> Option<AnyWindowHandle> {
        if !self.running {
            return None;
        }
        let declared = self.declared.clone();
        self.windows().into_iter().find_map(|mut window| {
            let key = window.cx.update(|window, _| window.is_window_active());
            let target = window.focus_target().map(NodeId::get);
            let secret = target
                .and_then(|node| declared.get(&node))
                .is_some_and(|field| field.secure && field.editable);
            (key && secret).then(|| handle(&mut window))
        })
    }

    fn check(&mut self, at: &str) {
        let failed = self
            .main()
            .read_with(|surface, cx| surface.core.read(cx).failed);
        assert!(!(failed && self.running), "{at}: a commit was refused");
        let holder = self.holder();
        assert_eq!(self.recorder.on.get(), holder.is_some(), "{at}");
        let open = self.stage.cx.windows();
        let roman: Vec<_> = self
            .recorder
            .roman()
            .into_iter()
            .filter(|window| open.contains(window))
            .collect();
        assert_eq!(roman, Vec::from_iter(holder), "{at}");
    }
}

#[test]
fn the_protection_is_held_exactly_while_a_secret_may_be_typed() -> TestResult {
    let mut taken = 0;
    for seed in 0..SEEDS {
        let mut app = App::open(seed)?;
        for step in 0..STEPS {
            app.step()?;
            app.check(&format!("seed {seed}, step {step}"));
        }
        taken += app
            .recorder
            .take()
            .iter()
            .filter(|call| **call == "on")
            .count();
        if seed % 2 == 0 {
            app.main().cx.update(|window, _| window.remove_window());
            app.stage.park();
        } else {
            app.stage.cx.cx.update(gpui::App::shutdown);
        }
        assert!(!app.recorder.on.get(), "seed {seed}: the end");
    }
    // The run is worth nothing if the protection is hardly ever taken.
    assert!(taken > 300, "taken {taken} times");
    Ok(())
}
