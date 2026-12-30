use super::{compile, run::*};
use std::{cell::RefCell, rc::Rc};

/// Records what a script does to its window.
#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Vec<String>>>);
impl Fake {
    fn note(&self, s: String) {
        self.0.borrow_mut().push(s);
    }
}
impl Screen for Fake {
    fn rect(&mut self, r: [i32; 4], color: i32) {
        self.note(format!("rect {r:?} {color:06x}"));
    }
    fn frame(&mut self, r: [i32; 4], color: i32) {
        self.note(format!("frame {r:?} {color:06x}"));
    }
    fn line(&mut self, r: [i32; 4], color: i32) {
        self.note(format!("line {r:?} {color:06x}"));
    }
    fn ellipse(&mut self, r: [i32; 4], color: i32, filled: bool) {
        self.note(format!("ellipse {r:?} {color:06x} {filled}"));
    }
    fn polygon(&mut self, p: &[i32], color: i32) {
        self.note(format!("polygon {p:?} {color:06x}"));
    }
    fn text(&mut self, x: i32, y: i32, s: &str, font: i32, color: i32) {
        self.note(format!("text {x} {y} {s} {font} {color:06x}"));
    }
    fn text_size(&mut self, s: &str, _: i32) -> (i32, i32) {
        (s.len() as i32 * 8, 16)
    }
    fn button(&mut self, r: [i32; 4], label: &str, pressed: bool) {
        self.note(format!("button {r:?} {label} {pressed}"));
    }
    fn title(&mut self, s: &str) {
        self.note(format!("title {s}"));
    }
    fn message(&mut self, s: &str) {
        self.note(format!("message {s}"));
    }
    fn timer(&mut self, ms: i32) {
        self.note(format!("timer {ms}"));
    }
    fn menus(&mut self, menus: &[(String, Vec<String>)]) {
        self.note(format!("menus {menus:?}"));
    }
    fn close(&mut self) {
        self.note("close".into());
    }
    fn log(&mut self, s: &str) {
        self.note(s.into());
    }
    fn random(&mut self) -> i32 {
        7
    }
    fn now(&mut self) -> i32 {
        1234
    }
    fn clock(&mut self) -> [i32; 6] {
        [2026, 12, 30, 9, 5, 0]
    }
}

fn machine(source: &str) -> (Machine<Fake>, Fake) {
    let fake = Fake::default();
    let program = compile(source).unwrap_or_else(|e| panic!("{e}\n{source}"));
    (Machine::new(program, fake.clone()), fake)
}
fn draws(source: &str) -> String {
    if source.contains("draw") {
        source.into()
    } else {
        format!("{source}\nfunction draw(w, h) {{}}")
    }
}
/// The log lines of a script's top level.
fn logs(source: &str) -> Vec<String> {
    let (mut m, fake) = machine(&draws(source));
    m.start().unwrap_or_else(|e| panic!("{e}\n{source}"));
    fake.0.take()
}
fn build_error(source: &str) -> String {
    compile(&draws(source)).err().expect(source).to_string()
}
fn run_error(source: &str) -> String {
    let (mut m, _) = machine(&draws(source));
    m.start()
        .and_then(|()| m.draw(100, 100))
        .expect_err(source)
        .to_string()
}

#[test]
fn values_and_operators() {
    for (code, want) in [
        ("1 + 2 * 3 ** 2 - 4 / 2", "17"),
        ("2 ** 3 ** 2", "512"),
        ("'a' + 1 + 2", "a12"),
        ("1 + 2 + 'a'", "3a"),
        ("7 % 3, -7 % 3", "1 -1"),
        ("0.1 + 0.2", "0.30000000000000004"),
        ("5 / 0, -0, 1e3, 0xff, .5", "Infinity 0 1000 255 0.5"),
        (
            "7.9 | 0, 5 & 3, 5 ^ 1, 1 << 4, -8 >> 1, ~5",
            "7 1 4 16 -4 -6",
        ),
        ("1 === 1.0, '1' == 1, null == undefined", "true false true"),
        ("'b' > 'a', 2 >= 2, undefined > 1", "true true false"),
        ("0 || 'x', 0 ?? 'x', 1 && 2", "x 0 2"),
        (
            "!0, !'a', !!'a', typeof 1, typeof 'a'",
            "true false true number string",
        ),
        ("true ? 1 : 2, false ? 1 : true ? 3 : 4", "1 3"),
        ("`a${1 + 1}b${`c${3}`}`", "a2bc3"),
        ("[1, [2, 3]], {a: 1, b: 'x'}", "1,2,3 {a: 1, b: x}"),
        ("'x' in {x: 1}, 'y' in {x: 1}", "true false"),
        ("[...[1, 2], 3].length, {...{a: 1}, a: 2}.a", "3 2"),
        (
            "Math.max(...[3, 9, 4]), Math.min(2, 1), Math.round(2.5), Math.round(-2.5)",
            "9 1 3 -2",
        ),
        (
            "Math.floor(-1.5), Math.abs(-3), Math.PI > 3.14, Math.hypot(3, 4)",
            "-2 3 true 5",
        ),
        (
            "parseInt('42px'), parseInt('ff', 16), Number('3.5'), Number('x'), isNaN(NaN)",
            "42 255 3.5 NaN true",
        ),
        (
            "(3.14159).toFixed(2), (255).toString(16), String(12)",
            "3.14 ff 12",
        ),
        ("random(5), Math.random() < 1, now()", "2 true 1234"),
        ("clock().hour", "9"),
        (
            "({a: {b: 5}}).a?.b, ({}).a?.b, ({}).a?.b.c",
            "5 undefined undefined",
        ),
        (
            "[].concat([1], 2), [1, 2, 3].slice(-2), [3, 1, 2].sort(), [10, 9].sort((a, b) => a - b)",
            "1,2 2,3 1,2,3 9,10",
        ),
        (
            "Array(3).fill(0), new Array(2).fill('x'), Array.from({length: 3}, (_, i) => i * i)",
            "0,0,0 x,x 0,1,4",
        ),
        (
            "[1, 2, 3, 4].filter(x => x % 2 === 0).map(x => x * 10)",
            "20,40",
        ),
        (
            "[1, 2, 3].reduce((a, b) => a + b, 0), [1, 2].reduce((a, b) => a * b)",
            "6 2",
        ),
        (
            "[5, 6].find(x => x > 5), [5, 6].findIndex(x => x > 9), [5].some(x => x > 4), [5].every(x => x > 9)",
            "6 -1 true false",
        ),
        (
            "[1, 2].includes(2), [1, 2].indexOf(3), ['a', 'b'].join('-'), [1, 2, 3].reverse()",
            "true -1 a-b 3,2,1",
        ),
        (
            "Object.keys({a: 1, b: 2}), Object.values({a: 1}), Object.entries({a: 1})",
            "a,b 1 a,1",
        ),
        (
            "'Hello'.toUpperCase(), 'a,b'.split(','), 'abc'[1], 'abc'.length",
            "HELLO a,b b 3",
        ),
        (
            "'5'.padStart(2, '0'), 'ab'.repeat(2), 'abc'.slice(1), 'abc'.substring(2, 0)",
            "05 abab bc ab",
        ),
        (
            "' x '.trim() + '|', 'abc'.indexOf('c'), 'aXa'.replace('X', '-'), 'A'.charCodeAt(0)",
            "x| 2 a-a 65",
        ),
        (
            "String.fromCharCode(72, 105), '\\u0041\\n'.length, 'é世'[1]",
            "Hi 2 世",
        ),
    ] {
        assert_eq!(logs(&format!("log({code})")), [want], "{code}");
    }
}

#[test]
fn statements_and_functions() {
    for (code, want) in [
        (
            "let s = 0; for (let i = 0; i < 5; i++) { if (i === 1) continue; if (i === 4) break; s += i } log(s)",
            "5",
        ),
        (
            "let n = 3, t = ''; while (n > 0) { t += n; n-- } log(t)",
            "321",
        ),
        ("let n = 0; do n++; while (n < 5)\nlog(n)", "5"),
        (
            "let t = ''; for (const c of 'abc') t = c + t; log(t)",
            "cba",
        ),
        (
            "let t = ''; for (const k in {a: 1, b: 2}) t += k; log(t)",
            "ab",
        ),
        (
            "let t = ''; for (const [k, v] of Object.entries({a: 1})) t += k + v; log(t)",
            "a1",
        ),
        (
            "function f(x) { switch (x) { case 1: return 'one'; case 2: case 3: return 'few'; default: return 'many' } } log(f(1), f(2), f(9))",
            "one few many",
        ),
        (
            "let t = ''; switch (1) { case 1: t += 'a'; case 2: t += 'b'; break; case 3: t += 'c' } log(t)",
            "ab",
        ),
        ("log(later()); function later() { return 'ok' }", "ok"),
        (
            "const add = (a, b = 10) => a + b; log(add(1), add(1, 2))",
            "11 3",
        ),
        (
            "function rest(a, ...b) { return b.length } log(rest(1, 2, 3))",
            "2",
        ),
        (
            "const {x, y: z} = {x: 1, y: 2}; const [a, , b] = [3, 4, 5]; log(x, z, a, b)",
            "1 2 3 5",
        ),
        ("const f = ({x, y}) => x * y; log(f({x: 3, y: 4}))", "12"),
        (
            "function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2) } log(fib(12))",
            "144",
        ),
        (
            "function outer() { let n = 0; const add = () => { n++; return n }; add(); return add() } log(outer())",
            "2",
        ),
        (
            "const make = () => { let n = 0; return () => ++n }; const a = make(), b = make(); a(); a(); log(a(), b())",
            "3 1",
        ),
        (
            "const fs = []; for (let i = 0; i < 3; i++) fs.push(() => i); log(fs.map(f => f()))",
            "0,1,2",
        ),
        (
            "const fs = []; for (const v of [4, 5]) { const w = v * 2; fs.push(() => w + v) } log(fs[0](), fs[1]())",
            "12 15",
        ),
        (
            "function g() { const fs = []; for (let i = 0; i < 4; i++) { fs.push(() => i); i++ } return fs.length + fs[1]() } log(g())",
            "5",
        ),
        (
            "const o = {n: 1, get(x) { return x + 1 }, 'a b': 2}; o.n += 4; o['k' + 1] = 7; o.n++; log(o.n, o.get(1), o['a b'], o.k1)",
            "6 2 2 7",
        ),
        ("const o = {a: 1, b: 2}; delete o.a; log(o)", "{b: 2}"),
        (
            "const g = [[1, 2], [3, 4]]; g[1][0] = 9; g[2] = [5]; log(g, g[9], g.length)",
            "1,2,9,4,5 undefined 3",
        ),
        (
            "const l = [1, 2, 3, 4]; l.splice(1, 2); l.unshift(0); l.push(8, 9); log(l, l.pop(), l.shift())",
            "1,4,8 9 0",
        ),
        ("let a = null; a ??= 5; a ||= 6; a &&= 7; log(a)", "7"),
        ("let i = 5; const v = i++ + ++i; log(v, i)", "12 7"),
        (
            "var a = 1\nvar b = 2\nif (a) { var c = 3 }\nlog(a + b + c)",
            "6",
        ),
        ("let a = 1 /* one */ // two\nlet b = a\n+ 2\nlog(b)", "3"),
        (
            "let t = ''; for (const [i, v] of ['a', 'b'].entries()) t += i + v; log(t)",
            "0a1b",
        ),
        ("console.log('x', 1)", "x 1"),
        (
            "const m = [[3, 'c'], [1, 'a']]; m.sort((p, q) => p[0] - q[0]); log(m[0][1])",
            "a",
        ),
        ("log([3, 1, 2].sort(() => Math.random() - 0.5).length)", "3"),
    ] {
        assert_eq!(logs(code), [want], "{code}");
    }
}

#[test]
fn drawing_buttons_menus_and_keys() {
    let (mut m, fake) = machine(
        r##"
        let n = 0, last = "";
        menu("Game", ["New", "Quit"]);
        title("T");
        function draw(w, h) {
          rect(0, 0, w, h, "silver");
          circle(50, 50, 10, "#f80");
          text(`n ${n}`, 5, 6);
          center("ab", 0, 0, 100, 20, "red", 21);
          button("Add", 10, 10, 40, 20);
          button("", 60, 10, 40, 20, 42);
        }
        function onPress(id) { if (id === "Add") n++; last = id }
        function onClick(x, y, b) { last = b + x }
        function onDrag(x, y) { last = "drag" + x }
        function onKey(k) { last = k }
        function onTick() { log(last) }
        "##,
    );
    m.start().unwrap();
    assert_eq!(
        fake.0.take(),
        [
            r#"menus [("Game", ["New", "Quit"])]"#,
            "title T",
            "timer 100"
        ]
    );
    m.draw(100, 80).unwrap();
    assert_eq!(
        fake.0.take(),
        [
            "rect [0, 0, 100, 80] c3c7cb",
            "ellipse [40, 40, 20, 20] ff8800 true",
            "text 5 6 n 0 0 000000",
            "text 42 2 ab 9 ff0000",
            "button [10, 10, 40, 20] Add false",
            "button [60, 10, 40, 20]  false",
        ]
    );
    let last = |m: &mut Machine<Fake>| {
        m.tick(0).unwrap();
        fake.0.take().join(";")
    };
    m.mouse_down(15, 15, 0).unwrap();
    // Let go outside and nothing happens.
    m.mouse_up(90, 70).unwrap();
    assert_eq!(last(&mut m), "");
    m.mouse_down(15, 15, 0).unwrap();
    m.mouse_up(16, 16).unwrap();
    assert_eq!(last(&mut m), "Add");
    m.mouse_down(65, 15, 0).unwrap();
    m.draw(100, 80).unwrap();
    m.mouse_up(65, 15).unwrap();
    let out = last(&mut m);
    assert!(out.contains("button [60, 10, 40, 20]  true"), "{out}");
    assert!(out.contains("n 1") && out.ends_with(";42"), "{out}");
    m.mouse_down(5, 70, 1).unwrap();
    assert_eq!(last(&mut m), "right5");
    m.mouse_move(9, 70).unwrap();
    assert_eq!(last(&mut m), "drag9");
    m.mouse_up(9, 70).unwrap();
    m.mouse_move(12, 70).unwrap();
    assert_eq!(last(&mut m), "drag9");
    m.key("ArrowLeft").unwrap();
    assert_eq!(last(&mut m), "ArrowLeft");
    m.command(2).unwrap();
    assert_eq!(last(&mut m), "Quit");
    m.command(9).unwrap();
}

#[test]
fn draw_called_from_an_event_waits_for_the_real_paint() {
    let (mut m, fake) = machine(
        "let n = 0; function draw(w, h) { rect(0, 0, w, h, 'red') } function onKey(k) { n++; draw(WIDTH, HEIGHT); log(n) } draw(1, 1)",
    );
    m.start().unwrap();
    m.key("a").unwrap();
    assert_eq!(fake.0.take(), ["1"]);
}

#[test]
fn build_errors_name_the_line_and_the_fix() {
    for (code, want) in [
        ("let a = 1\nlet b = c + 1", "Line 2: `c` is not defined."),
        ("let score = 1\nlog(scoer)", "Did you mean `score`?"),
        (
            "ctx.fillRect(0, 0, 1, 1)",
            "Call rect(), circle() and text()",
        ),
        ("setInterval(() => {}, 5)", "onTick() and call timer(ms)"),
        ("class A {}", "Line 1: Classes are not supported"),
        ("const d = new Date()", "Use clock()"),
        ("const s = new Set()", "plain lists and objects"),
        ("function f() { return this.x }", "`this` is not supported"),
        ("const a = 1; a = 2", "`a` is const"),
        ("let a; let a", "declared twice"),
        ("text = 5", "built in"),
        (
            "function f() {\n let x = 1",
            "The `{` on line 1 is never closed.",
        ),
        ("let a = 1 }", "This `}` closes nothing"),
        ("if (1 { }", "Expected `)` to close if (...), found `{`."),
        ("let a = (1 + 2", "Expected `)`"),
        ("let s = 'abc", "no closing '"),
        ("let s = `abc", "no closing `"),
        ("let r = /a/", "Regular expressions"),
        ("Math.foo(1)", "Math has floor, ceil"),
        ("function onMouseDown(x) {}", "The events are draw, onPress"),
        (
            "function draw(w, h) { button('a', 0, 0, 9, 9) }",
            "need function onPress(id)",
        ),
        ("return 5", "inside a function"),
        ("break", "inside a loop"),
        ("async function f() {}", "Waiting is not supported"),
        ("let a = 1 let b = 2", "Expected `;` or a new line"),
        ("let 5 = 1", "Expected a variable name, found the number 5."),
        ("let a = #", "does not belong here"),
    ] {
        let e = build_error(code);
        assert!(e.contains(want), "{code}\n{e}");
    }
    assert_eq!(
        compile("let a = 1").err().unwrap().to_string(),
        "Line 1: The script needs function draw(w, h) to paint the window."
    );
}

/// Scripts run inside the sandbox, which has its own stack. Unoptimized
/// native frames are far larger, so deep calls get a roomy thread here.
fn roomy(f: fn()) {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn runtime_errors_name_the_value() {
    roomy(check_runtime_errors);
}
fn check_runtime_errors() {
    for (code, want) in [
        (
            "let p\nlog(p.x)",
            "Line 2: Cannot read `x` because p is undefined.",
        ),
        (
            "const g = []\nlog(g[3][1])",
            "Cannot read `1` because g[3] is undefined.",
        ),
        (
            "const o = {}\nlet a = o.n + 1",
            "Line 2: Arithmetic needs numbers, but o.n is undefined.",
        ),
        ("const o = {}; o.n++", "o.n is undefined"),
        (
            "const o = {}; o.go()",
            "Cannot call o.go(...) because o.go is undefined.",
        ),
        ("[1].foo()", "a list has no function foo()"),
        (
            "rect(0, 0, 1, 1, 'red')",
            "rect() only works while draw(w, h) runs",
        ),
        (
            "function draw(w, h) {\n  rect(0, 0, w, 'red') }",
            "Line 2: rect(x, y, w, h, color): h must be a number, but it is \"red\".",
        ),
        (
            "function draw(w, h) { rect(0, 0, w, h, 'blurple') }",
            "color must be a color such as",
        ),
        (
            "function draw(w, h) { rect(0, 0, w, h) }",
            "color must be a color, but it is missing",
        ),
        (
            "function draw(w, h) { message('x') }",
            "does not work inside draw",
        ),
        (
            "let i = 0\nwhile (true) { i++ }",
            "Line 2: This ran for too long.",
        ),
        ("function f() { f() }\nf()", "f calls itself too many times"),
        ("for (const x of 5) {}", "needs a list, but 5 is a number"),
        ("const l = []; for (;;) l.push(...Array(1000))", "Line 1: "),
        ("Array(-1)", "not a length"),
        ("let s = 'x'; for (;;) s += s", "one megabyte"),
    ] {
        let e = run_error(code);
        assert!(e.contains(want), "{code}\n{e}");
    }
}

/// The parser runs in the desktop's own process, on text a model wrote.
#[test]
fn hostile_nesting_is_an_error_and_not_a_crash() {
    let n = 8000;
    for code in [
        format!("log({}1{})", "(".repeat(n), ")".repeat(n)),
        format!("log({}1{})", "[".repeat(n), "]".repeat(n)),
        format!("log({}1)", "!".repeat(n)),
        format!("log(1{})", "+1".repeat(n)),
        format!("log(a{})", ".b".repeat(n)),
        "{".repeat(n),
        "if(1)".repeat(4000),
        "if(1);else ".repeat(2500),
        "x=>".repeat(n),
        "1?".repeat(n),
        "a=".repeat(n),
        "`${".repeat(n),
        "function f(){".repeat(2000),
        "1**".repeat(n),
        "let [".repeat(3000),
        format!("x={}", "{a:".repeat(n)),
        // Neither the groups nor the chains are too long on their own, but
        // each chain makes the tree under the next one taller.
        format!(
            "log({}1{})",
            "(".repeat(100),
            format!("{})", "+1".repeat(110)).repeat(100)
        ),
        format!(
            "log({}a{})",
            "(".repeat(100),
            format!("{})", ".b".repeat(110)).repeat(100)
        ),
        format!(
            "log({}a{})",
            "(".repeat(50),
            format!("{})", "[0]()".repeat(50)).repeat(50)
        ),
        format!(
            "log({}1{})",
            "`${".repeat(6),
            format!("{}}}`", "+1".repeat(110)).repeat(6)
        ),
        format!(
            "log({}1{})",
            "(()=>{return ".repeat(30),
            format!("{}}})()", "+1".repeat(110)).repeat(30)
        ),
        format!(
            "log({}1{})",
            "[".repeat(100),
            format!("{}]", "+1".repeat(110)).repeat(100)
        ),
    ] {
        // The rest of the script is fine, so only the nesting can be at fault.
        let whole = format!("function draw(w, h) {{}}\n{code}");
        let e = compile(&whole)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(
            ["nested too deeply", "too long"]
                .iter()
                .any(|w| e.contains(w))
                || code.starts_with("let ["),
            "{}: {e}",
            &code[..20]
        );
    }
    // A long list of long chains is wide and not tall.
    let wide = format!(
        "function draw(w, h) {{}} log([{}])",
        format!("1{},", "+1".repeat(110)).repeat(100)
    );
    assert_eq!(compile(&wide).err().map(|e| e.to_string()), None);
    let tallest = format!(
        "function draw(w, h) {{}} log({}1{}{})",
        "[".repeat(90),
        "+1".repeat(100),
        "]".repeat(90)
    );
    assert_eq!(compile(&tallest).err().map(|e| e.to_string()), None);
    assert!(compile(&" ".repeat(super::SCRIPT_LIMIT + 1)).is_err());
}

/// Any prefix and any single changed byte parses or fails, never panics.
#[test]
fn damaged_scripts_never_panic() {
    let source = r#"let a = [1, {b: `x${2}y`, c}], c = 'q\n'; const f = ({x}, [y] = [1], ...z) => { for (let i = 0; i < 3; i++) { if (x?.[y] ?? 1) continue; else break } };
switch (a) { case 1: do { a += 0x1f } while (0) } function draw(w, h) { text(`${a}`, 1, 2, "red") } /* é世 */"#;
    let source: Vec<char> = source.chars().collect();
    for i in 0..source.len() {
        let _ = compile(&source[..i].iter().collect::<String>());
        for c in ['{', '}', '(', '`', '"', '$', '.', '=', '0', '\n', '世'] {
            let mut s = source.clone();
            s[i] = c;
            let _ = compile(&s.iter().collect::<String>());
        }
    }
}

#[test]
fn a_local_function_does_not_leak_its_environment() {
    let (mut m, _) = machine(
        "function draw(w, h) { const big = Array(1000).fill(0); const f = () => big.length; f() }",
    );
    m.start().unwrap();
    m.draw(10, 10).unwrap();
    let before = m.environments();
    for _ in 0..200 {
        m.draw(10, 10).unwrap();
    }
    assert_eq!(m.environments(), before);
}
