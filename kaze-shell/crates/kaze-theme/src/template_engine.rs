use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs, io};

use kaze_core::util::file_utils::read_regular_file_bounded;

use crate::color::{cam_from_int, solve_to_int, Color, Hct};
use crate::palette::GeneratedPalette;

const MAX_PARSE_DEPTH: usize = 64;
const MAX_RENDER_STEPS: usize = 100_000;
const MAX_RENDER_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_RANGE_ITERATIONS: usize = 10_000;
const MAX_TEMPLATE_FILE_BYTES: u64 = 4 * 1024 * 1024;

pub type ModeMap = HashMap<String, String>;
pub type ThemeData = HashMap<String, ModeMap>;

#[derive(Clone, Debug)]
pub struct RenderOptions {
    pub default_mode: String,
    pub image_path: String,
    pub closest_color: String,
    pub config_dir: String,
    pub config_file: String,
    pub scheme_type: String,
    pub icon_theme: String,
    pub config_table: Option<toml::Table>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            default_mode: "dark".into(),
            image_path: String::new(),
            closest_color: String::new(),
            config_dir: String::new(),
            config_file: String::new(),
            scheme_type: "content".into(),
            icon_theme: String::new(),
            config_table: None,
        }
    }
}

impl RenderOptions {
    pub fn set_config_path(&mut self, path: &Path) {
        self.config_dir = path
            .parent()
            .map_or_else(String::new, |p| p.to_string_lossy().into_owned());
        self.config_file = path.to_string_lossy().into_owned();
    }
}

#[derive(Clone, Debug)]
pub struct TemplateContext {
    pub theme_data: ThemeData,
    pub options: RenderOptions,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderResult {
    pub text: String,
    pub error_count: usize,
}

pub fn make_theme_data(palette: &GeneratedPalette) -> ThemeData {
    [("dark", &palette.dark), ("light", &palette.light)]
        .into_iter()
        .map(|(mode, colors)| {
            (
                mode.to_owned(),
                colors
                    .iter()
                    .map(|(key, &argb)| (key.clone(), Color::from_argb(argb).to_hex()))
                    .collect(),
            )
        })
        .collect()
}

pub fn create_context(palette: &GeneratedPalette, options: RenderOptions) -> TemplateContext {
    TemplateContext::new(make_theme_data(palette), options)
}

pub fn render_palette(
    text: &str,
    palette: &GeneratedPalette,
    options: RenderOptions,
) -> RenderResult {
    create_context(palette, options).render(text)
}

pub fn render_template(text: &str, context: &TemplateContext) -> RenderResult {
    parse_template(text).render(context)
}

impl TemplateContext {
    pub fn new(theme_data: ThemeData, options: RenderOptions) -> Self {
        Self {
            theme_data,
            options,
        }
    }

    pub fn render(&self, text: &str) -> RenderResult {
        render_template(text, self)
    }

    pub fn render_file(&self, input: &Path, output: &Path) -> io::Result<()> {
        let raw = read_regular_file_bounded(input, MAX_TEMPLATE_FILE_BYTES, false)?;
        let source = String::from_utf8(raw)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let rendered = self.render(&source);
        if rendered.error_count != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} template error(s)", rendered.error_count),
            ));
        }
        if read_regular_file_bounded(output, MAX_RENDER_OUTPUT_BYTES as u64, false)
            .is_ok_and(|previous| previous == rendered.text.as_bytes())
        {
            return Ok(());
        }
        let target = crate::kde_color_scheme::write_target(output)?;
        let permissions = fs::metadata(&target).ok().map(|meta| meta.permissions());
        crate::kde_color_scheme::write_atomic(&target, rendered.text.as_bytes(), permissions, false)
    }

    pub fn process_config_templates(&self, root: &toml::Table, path: &Path) -> bool {
        let mut ok = true;
        let mut context = self.clone();
        context.options.set_config_path(path);
        for entry in parse_config_templates(root, path, &self.options.default_mode, &HashSet::new())
        {
            context.options.closest_color.clear();
            if !entry.compare_to.is_empty() && !entry.colors_to_compare.is_empty() {
                let compare = context.render(&entry.compare_to);
                if compare.error_count == 0 {
                    if let Some(closest) =
                        find_closest_color(&compare.text, &entry.colors_to_compare)
                    {
                        context.options.closest_color = closest.to_owned();
                    }
                }
            }
            let run_paths = |command| {
                let Some(command) = context.render_command(command) else {
                    return Vec::new();
                };
                Command::new("/bin/sh")
                    .arg("-c")
                    .arg(command)
                    .stdin(Stdio::null())
                    .output()
                    .ok()
                    .filter(|output| output.status.success())
                    .map_or_else(Vec::new, |output| {
                        dynamic_paths(path, &String::from_utf8_lossy(&output.stdout)).collect()
                    })
            };
            let input = run_paths(&entry.input_path_dynamic)
                .into_iter()
                .next()
                .or(entry.input_path.clone());
            let mut outputs = entry.output_paths.clone();
            outputs.extend(run_paths(&entry.output_path_dynamic));
            if !outputs.is_empty() {
                context.run_hook(&entry.pre_hook);
            }
            let mut outputs_ok = true;
            for output in &outputs {
                if !entry.should_skip_output(output) {
                    outputs_ok &= input
                        .as_ref()
                        .is_some_and(|input| context.render_file(input, output).is_ok());
                }
            }
            if outputs_ok
                && (!outputs.is_empty()
                    || !entry.post_hook.is_empty()
                    || !entry.post_action.is_empty())
            {
                ok &=
                    apply_post_action(&entry.post_action, &outputs, &context.options.default_mode);
                context.run_hook(&entry.post_hook);
            }
            ok &= outputs_ok;
        }
        ok
    }

    fn render_command(&self, command: &str) -> Option<String> {
        if command.is_empty() {
            return None;
        }
        let rendered = self.render(command);
        (rendered.error_count == 0 && !rendered.text.is_empty()).then_some(rendered.text)
    }

    fn run_hook(&self, hook: &str) {
        if let Some(command) = self.render_command(hook) {
            let _ = Command::new("/bin/sh")
                .arg("-c")
                .arg(command)
                .stdin(Stdio::null())
                .status();
        }
    }

    fn color(&self, name: &str, mode: &str) -> Option<&str> {
        let mode = if mode == "default" {
            &self.options.default_mode
        } else {
            mode
        };
        self.theme_data.get(mode)?.get(name).map(String::as_str)
    }

    fn palette_source(&self, family: &str) -> Option<CamPalette> {
        let name = match family {
            "primary" | "secondary" | "tertiary" | "error" => family,
            "neutral" => "surface",
            "neutral_variant" => "surface_variant",
            _ => return None,
        };
        let source = Color::from_hex(self.color(name, "default")?).ok()?;
        let cam = cam_from_int(source.to_argb());
        Some(CamPalette {
            hue: cam.hue,
            chroma: cam.chroma,
        })
    }
}

fn apply_post_action(action: &str, outputs: &[PathBuf], mode: &str) -> bool {
    if action.is_empty() {
        return true;
    }
    let [output] = outputs else {
        return false;
    };
    match action {
        "kde-color-scheme" => crate::kde_color_scheme::apply_kde_color_scheme(output).success,
        crate::firefox_theme::FIREFOX_THEME_POST_ACTION => {
            let (Some(home), Ok(exe)) = (home_dir(), env::current_exe()) else {
                return false;
            };
            let xdg = |name| {
                env::var_os(name)
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
            };
            let paths = crate::firefox_theme::FirefoxThemePaths::from_roots(
                &home,
                xdg("XDG_CONFIG_HOME").as_deref(),
                xdg("XDG_CACHE_HOME").as_deref(),
                xdg("XDG_RUNTIME_DIR").as_deref(),
                &env::temp_dir(),
                crate::firefox_theme::default_css_assets_dir(),
                unsafe { libc::getuid() },
            );
            crate::firefox_theme::apply_firefox_theme(&paths, output, &exe, mode).success
        }
        _ => false,
    }
}

#[derive(Clone, Copy)]
struct CamPalette {
    hue: f64,
    chroma: f64,
}

impl CamPalette {
    fn tone(self, tone: i32) -> Color {
        Color::from_argb(solve_to_int(self.hue, self.chroma, f64::from(tone)))
    }
}

const PALETTE_TONES: [i32; 18] = [
    0, 5, 10, 15, 20, 25, 30, 35, 40, 50, 60, 70, 80, 90, 95, 98, 99, 100,
];

#[derive(Debug)]
struct Expression<'a> {
    raw: &'a str,
    base: &'a str,
    filters: Vec<Filter<'a>>,
}

#[derive(Clone, Copy, Debug)]
struct Filter<'a> {
    name: &'a str,
    arg: Option<&'a str>,
}

impl<'a> Expression<'a> {
    fn new(raw: &'a str) -> Self {
        let mut quote = None;
        let mut start = 0;
        let mut base = raw;
        let mut filters = Vec::new();
        for (pos, ch) in raw.char_indices() {
            match (quote, ch) {
                (None, '\'' | '"') => quote = Some(ch),
                (Some(mark), ch) if mark == ch => quote = None,
                (None, '|') => {
                    if start == 0 {
                        base = trim(&raw[..pos]);
                    } else {
                        filters.push(Filter::new(&raw[start..pos]));
                    }
                    start = pos + 1;
                }
                _ => {}
            }
        }
        if start != 0 && start < raw.len() {
            filters.push(Filter::new(&raw[start..]));
        }
        Self { raw, base, filters }
    }
}

impl<'a> Filter<'a> {
    fn new(text: &'a str) -> Self {
        let text = trim(text);
        if let Some((name, arg)) = text.split_once(':') {
            let (name, arg) = (trim(name), trim(arg));
            if !arg.is_empty() && ident(name, false) {
                return Self {
                    name,
                    arg: Some(arg),
                };
            }
        }
        if let Some((name, arg)) = text.split_once([' ', '\t']) {
            return Self {
                name,
                arg: Some(trim(arg)),
            };
        }
        Self {
            name: text,
            arg: None,
        }
    }

    fn number(self) -> Result<f64, ()> {
        match self.arg {
            None => Ok(0.0),
            Some(text) => parse_number(text),
        }
    }
}

fn parse_number(text: &str) -> Result<f64, ()> {
    let text = trim(text);
    if text.starts_with('+') {
        return Err(());
    }
    match text.parse::<f64>() {
        Ok(n) if n.is_finite() => Ok(n),
        _ => Err(()),
    }
}

fn trim(text: &str) -> &str {
    text.trim_matches(|ch: char| ch.is_ascii_whitespace() || ch == '\x0b')
}

fn ident(text: &str, digits: bool) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'_' || (digits && b.is_ascii_digit()))
}

#[derive(Debug)]
enum Node<'a> {
    Text(&'a str),
    Expr(Expression<'a>),
    For {
        vars: Vec<&'a str>,
        iterable: &'a str,
        body: Vec<Node<'a>>,
    },
    If {
        condition: Expression<'a>,
        negated: bool,
        yes: Vec<Node<'a>>,
        no: Vec<Node<'a>>,
    },
}

#[derive(Debug)]
pub struct ParsedTemplate<'a> {
    nodes: Vec<Node<'a>>,
    error_count: usize,
}

pub fn parse_template(text: &str) -> ParsedTemplate<'_> {
    let mut parser = Parser {
        tokens: tokenize(text).into_iter().peekable(),
        error_count: 0,
    };
    let nodes = parser.nodes(&[], 0);
    ParsedTemplate {
        nodes,
        error_count: parser.error_count,
    }
}

impl ParsedTemplate<'_> {
    pub fn render(&self, context: &TemplateContext) -> RenderResult {
        let mut render = Renderer {
            context,
            error_count: self.error_count,
            scopes: Vec::new(),
            steps: 0,
            filter_bytes: 0,
            limit_exceeded: false,
        };
        let mut text = String::new();
        render.nodes(&self.nodes, &mut text);
        RenderResult {
            text,
            error_count: render.error_count,
        }
    }

    pub fn error_count(&self) -> usize {
        self.error_count
    }
}

#[derive(Clone, Copy)]
enum Token<'a> {
    Text(&'a str),
    Block(&'a str),
}

fn tokenize(text: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut cursor = 0;
    while let Some(start) = text[cursor..].find("<*").map(|at| cursor + at) {
        let body = start + 2;
        let Some(close) = text[body..].find("*>").map(|at| body + at) else {
            break;
        };
        let end = close + 2;
        let line_start = text[..start].rfind('\n').map_or(0, |at| at + 1);
        let after = end
            + text[end..]
                .bytes()
                .take_while(|b| matches!(b, b' ' | b'\t'))
                .count();
        let (start, end) = if trim(&text[line_start..start]).is_empty() {
            match text.as_bytes().get(after) {
                None => (line_start, after),
                Some(b'\n') => (line_start, after + 1),
                _ => (start, end),
            }
        } else {
            (start, end)
        };
        if start > cursor {
            tokens.push(Token::Text(&text[cursor..start]));
        }
        tokens.push(Token::Block(trim(&text[body..close])));
        cursor = end;
    }
    if cursor < text.len() {
        tokens.push(Token::Text(&text[cursor..]));
    }
    tokens
}

struct Parser<'a> {
    tokens: std::iter::Peekable<std::vec::IntoIter<Token<'a>>>,
    error_count: usize,
}

impl<'a> Parser<'a> {
    fn nodes(&mut self, stops: &[&str], depth: usize) -> Vec<Node<'a>> {
        if depth >= MAX_PARSE_DEPTH {
            self.error_count += 1;
            return Vec::new();
        }
        let mut nodes = Vec::new();
        while let Some(token) = self.tokens.peek().copied() {
            if matches!(token, Token::Block(cmd) if stops.iter().any(|stop| cmd.starts_with(stop)))
            {
                break;
            }
            self.tokens.next();
            match token {
                Token::Text(text) => parse_text(text, &mut nodes),
                Token::Block(cmd) => {
                    if let Some(header) = cmd.strip_prefix("for ") {
                        if let Some((vars, iterable)) = for_parts(header) {
                            let body = self.nodes(&["endfor"], depth + 1);
                            self.tokens.next();
                            nodes.push(Node::For {
                                vars: vars.split_terminator(',').map(trim).collect(),
                                iterable,
                                body,
                            });
                        } else {
                            self.error_count += 1;
                        }
                    } else if let Some(header) = cmd.strip_prefix("if ") {
                        let header = trim(header);
                        let (negated, header) = match header.strip_prefix("not ") {
                            Some(rest) => (true, trim(rest)),
                            None => (false, header),
                        };
                        let condition =
                            match header.strip_prefix("{{").and_then(|s| s.strip_suffix("}}")) {
                                Some(inner) if !inner.is_empty() && !inner.contains('\n') => {
                                    trim(inner)
                                }
                                _ => header,
                            };
                        let yes = self.nodes(&["else", "endif"], depth + 1);
                        let no = if matches!(self.tokens.peek(), Some(Token::Block("else"))) {
                            self.tokens.next();
                            self.nodes(&["endif"], depth + 1)
                        } else {
                            Vec::new()
                        };
                        self.tokens.next();
                        nodes.push(Node::If {
                            condition: Expression::new(condition),
                            negated,
                            yes,
                            no,
                        });
                    }
                }
            }
        }
        nodes
    }
}

fn for_parts(header: &str) -> Option<(&str, &str)> {
    if header.contains(['\n', '\r']) {
        return None;
    }
    header.match_indices("in").find_map(|(i, _)| {
        let (before, after) = (&header[..i], &header[i + 2..]);
        if before.ends_with(char::is_whitespace) && after.starts_with(char::is_whitespace) {
            let (vars, iterable) = (trim(before), trim(after));
            if !vars.is_empty() && !iterable.is_empty() {
                return Some((vars, iterable));
            }
        }
        None
    })
}

fn parse_text<'a>(text: &'a str, nodes: &mut Vec<Node<'a>>) {
    let mut cursor = 0;
    let mut search = 0;
    while let Some(start) = text[search..].find("{{").map(|i| search + i) {
        let body = start + 2;
        let Some(close) = text[body..].find(['}', '\n']).map(|i| body + i) else {
            break;
        };
        if close > body && text[close..].starts_with("}}") {
            if start > cursor {
                nodes.push(Node::Text(&text[cursor..start]));
            }
            nodes.push(Node::Expr(Expression::new(trim(&text[body..close]))));
            cursor = close + 2;
            search = cursor;
        } else if text.as_bytes()[close] == b'\n' || !text[close..].starts_with("}}") {
            search = close + 1;
        } else {
            search = start + 1;
        }
    }
    if cursor < text.len() {
        nodes.push(Node::Text(&text[cursor..]));
    }
}

#[derive(Clone, Copy)]
struct RichColor {
    rgb: Color,
    alpha: f64,
}

impl From<Color> for RichColor {
    fn from(rgb: Color) -> Self {
        Self { rgb, alpha: 1.0 }
    }
}

#[derive(Clone)]
enum Value<'a> {
    Text(Cow<'a, str>),
    Color(RichColor),
    Bool(bool),
    Number(f64),
    Table(&'a toml::Table),
    Array(&'a [toml::Value]),
    ColorModes(&'a str),
    ToneModes(Color),
    Loop(usize, usize),
}

impl<'a> Value<'a> {
    fn text(s: &'a str) -> Self {
        Self::Text(Cow::Borrowed(s))
    }

    fn from_toml(value: &'a toml::Value) -> Option<Self> {
        Some(match value {
            toml::Value::String(s) => Self::text(s),
            toml::Value::Integer(i) => Self::Number(*i as f64),
            toml::Value::Float(f) => Self::Number(*f),
            toml::Value::Boolean(b) => Self::Bool(*b),
            toml::Value::Table(t) => Self::Table(t),
            toml::Value::Array(a) => Self::Array(a),
            toml::Value::Datetime(_) => return None,
        })
    }

    fn as_text(&self) -> Cow<'_, str> {
        match self {
            Self::Text(s) => Cow::Borrowed(s),
            Self::Color(color) => Cow::Owned(color.rgb.to_hex()),
            Self::Bool(b) => Cow::Borrowed(if *b { "true" } else { "false" }),
            Self::Number(n) => {
                let rounded = n.round();
                Cow::Owned(if (n - rounded).abs() < 1.0e-9 {
                    (rounded as i64).to_string()
                } else {
                    decimal(*n)
                })
            }
            _ => Cow::Borrowed(""),
        }
    }

    fn truthy(&self) -> bool {
        match self {
            Self::Text(s) => {
                let s = trim(s);
                !s.is_empty()
                    && s != "0"
                    && !s.eq_ignore_ascii_case("false")
                    && !s.eq_ignore_ascii_case("none")
            }
            Self::Bool(b) => *b,
            Self::Number(n) => *n != 0.0,
            Self::Table(t) => !t.is_empty(),
            Self::Array(a) => !a.is_empty(),
            _ => true,
        }
    }

    fn to_color(&self) -> Result<RichColor, ()> {
        match self {
            Self::Color(c) => Ok(*c),
            Self::Text(s) => Color::from_hex(s).map(Into::into).map_err(|_| ()),
            _ => Err(()),
        }
    }
}

fn decimal(n: f64) -> String {
    if !n.is_finite() {
        return match n {
            n if n.is_nan() => "nan".into(),
            n if n.is_sign_negative() => "-inf".into(),
            _ => "inf".into(),
        };
    }
    let normal = n.to_string();
    if normal.len() <= 5 {
        return normal;
    }
    let scientific = format!("{n:e}");
    if let Some((mantissa, exp)) = scientific
        .split_once('e')
        .and_then(|(m, exp)| exp.parse::<i32>().ok().map(|e| (m, e)))
    {
        let scientific = format!("{mantissa}e{exp:+03}");
        if scientific.len() < normal.len() {
            return scientific;
        }
    }
    normal
}

#[derive(Clone, Copy)]
enum Format {
    Hex,
    Stripped,
    Rgb,
    Csv,
    Rgba,
    Hsl,
    Hsla,
    Red,
    Green,
    Blue,
    Alpha,
    Hue,
    Saturation,
    Lightness,
}

impl Format {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "hex" => Self::Hex,
            "hex_stripped" => Self::Stripped,
            "rgb" => Self::Rgb,
            "rgb_csv" => Self::Csv,
            "rgba" => Self::Rgba,
            "hsl" => Self::Hsl,
            "hsla" => Self::Hsla,
            "red" => Self::Red,
            "green" => Self::Green,
            "blue" => Self::Blue,
            "alpha" => Self::Alpha,
            "hue" => Self::Hue,
            "saturation" => Self::Saturation,
            "lightness" => Self::Lightness,
            _ => return None,
        })
    }

    fn color(self, color: RichColor) -> String {
        let Color { r, g, b } = color.rgb;
        match self {
            Self::Hex => color.rgb.to_hex(),
            Self::Stripped => format!("{r:02x}{g:02x}{b:02x}"),
            Self::Rgb => format!("rgb({r}, {g}, {b})"),
            Self::Csv => format!("{r},{g},{b}"),
            Self::Rgba => format!("rgba({r}, {g}, {b}, {})", decimal(color.alpha)),
            Self::Red => r.to_string(),
            Self::Green => g.to_string(),
            Self::Blue => b.to_string(),
            Self::Alpha => decimal(color.alpha),
            _ => {
                let (h, s, l) = color.rgb.to_hsl();
                let (h, s, l) = (h as i32, (s * 100.0) as i32, (l * 100.0) as i32);
                match self {
                    Self::Hsl => format!("hsl({h}, {s}%, {l}%)"),
                    Self::Hsla => format!("hsla({h}, {s}%, {l}%, {})", decimal(color.alpha)),
                    Self::Hue => h.to_string(),
                    Self::Saturation => s.to_string(),
                    _ => l.to_string(),
                }
            }
        }
    }
}

struct Renderer<'a> {
    context: &'a TemplateContext,
    error_count: usize,
    scopes: Vec<[Option<(&'a str, Value<'a>)>; 3]>,
    steps: usize,
    filter_bytes: usize,
    limit_exceeded: bool,
}

impl<'a> Renderer<'a> {
    fn push_output(&mut self, out: &mut String, piece: &str) {
        if self.limit_exceeded {
            return;
        }
        if out.len().saturating_add(piece.len()) > MAX_RENDER_OUTPUT_BYTES {
            self.limit_exceeded = true;
            self.error_count += 1;
            return;
        }
        out.push_str(piece);
    }

    fn nodes(&mut self, nodes: &[Node<'a>], out: &mut String) {
        for node in nodes {
            if self.limit_exceeded {
                break;
            }
            self.steps = self.steps.saturating_add(1);
            if self.steps > MAX_RENDER_STEPS {
                self.limit_exceeded = true;
                self.error_count += 1;
                break;
            }
            match node {
                Node::Text(text) => self.push_output(out, text),
                Node::Expr(expr) => {
                    let rendered = self.expression(expr).as_text().into_owned();
                    self.push_output(out, &rendered);
                }
                Node::If {
                    condition,
                    negated,
                    yes,
                    no,
                } => {
                    let truthy = self.expression(condition).truthy() != *negated;
                    self.nodes(if truthy { yes } else { no }, out);
                }
                Node::For {
                    vars,
                    iterable,
                    body,
                } => self.iterate(vars, iterable, body, out),
            }
        }
    }

    fn iterate(
        &mut self,
        vars: &[&'a str],
        iterable: &'a str,
        body: &[Node<'a>],
        out: &mut String,
    ) {
        let context = self.context;
        if let Some((start, end)) = iterable.split_once("..") {
            fn integer(text: &str) -> bool {
                let digits = text.strip_prefix('-').map_or(text, |digits| digits);
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
            }
            if integer(start) && integer(end) {
                if let (Ok(start), Ok(end)) = (start.parse::<i32>(), end.parse::<i32>()) {
                    let total = (i64::from(end) - i64::from(start)).max(0) as usize;
                    if total > MAX_RANGE_ITERATIONS {
                        self.limit_exceeded = true;
                        self.error_count += 1;
                        return;
                    }
                    for (index, n) in (start..end).enumerate() {
                        if self.limit_exceeded {
                            break;
                        }
                        self.iteration(
                            vars,
                            Value::Number(f64::from(n)),
                            None,
                            (index, total),
                            body,
                            out,
                        );
                    }
                } else {
                    self.error_count += 1;
                }
                return;
            }
        }
        if iterable == "colors" {
            let names: BTreeSet<_> = context
                .theme_data
                .values()
                .flat_map(|colors| {
                    colors
                        .iter()
                        .filter_map(|(name, color)| (!color.is_empty()).then_some(name.as_str()))
                })
                .collect();
            let total = names.len();
            for (index, name) in names.into_iter().enumerate() {
                if self.limit_exceeded {
                    break;
                }
                self.iteration(
                    vars,
                    Value::text(name),
                    Some(Value::ColorModes(name)),
                    (index, total),
                    body,
                    out,
                );
            }
            return;
        }
        if let Some(family) = iterable.strip_prefix("palettes.") {
            if let Some(palette) = context.palette_source(family) {
                for (index, tone) in PALETTE_TONES.into_iter().enumerate() {
                    if self.limit_exceeded {
                        break;
                    }
                    self.iteration(
                        vars,
                        Value::ToneModes(palette.tone(tone)),
                        None,
                        (index, PALETTE_TONES.len()),
                        body,
                        out,
                    );
                }
            }
            return;
        }
        match self.scope_root(iterable) {
            Some(Value::Array(array)) => {
                for (index, item) in array.iter().enumerate() {
                    if self.limit_exceeded {
                        break;
                    }
                    if let Some((key, value)) = item
                        .as_table()
                        .and_then(|t| t.get("key").zip(t.get("value")))
                    {
                        self.iteration(
                            vars,
                            Value::from_toml(key).unwrap_or(Value::text("")),
                            Value::from_toml(value),
                            (index, array.len()),
                            body,
                            out,
                        );
                    } else {
                        let value = Value::from_toml(item).unwrap_or(Value::text(""));
                        self.iteration(vars, value, None, (index, array.len()), body, out);
                    }
                }
            }
            Some(Value::Table(table)) => {
                for (index, (key, value)) in table.iter().enumerate() {
                    if self.limit_exceeded {
                        break;
                    }
                    let value = Value::from_toml(value).unwrap_or(Value::text(""));
                    self.iteration(
                        vars,
                        Value::text(key),
                        Some(value),
                        (index, table.len()),
                        body,
                        out,
                    );
                }
            }
            _ => {}
        }
    }

    fn iteration(
        &mut self,
        vars: &[&'a str],
        item: Value<'a>,
        second: Option<Value<'a>>,
        position: (usize, usize),
        body: &[Node<'a>],
        out: &mut String,
    ) {
        self.scopes.push([
            Some(("loop", Value::Loop(position.0, position.1))),
            vars.first().map(|&name| (name, item)),
            vars.get(1).copied().zip(second),
        ]);
        self.nodes(body, out);
        self.scopes.pop();
    }

    fn scope_root(&self, name: &str) -> Option<Value<'a>> {
        for frame in self.scopes.iter().rev() {
            if let Some((_, value)) = frame.iter().rev().flatten().find(|(key, _)| *key == name) {
                return Some(value.clone());
            }
        }
        self.context
            .options
            .config_table
            .as_ref()
            .and_then(|table| match name {
                "config" => Some(Value::Table(table)),
                "icon_theme" => Some(Value::text(&self.context.options.icon_theme)),
                _ => None,
            })
    }

    fn scoped(&self, base: &str) -> Result<Option<Value<'a>>, ()> {
        let mut parts = base.split_terminator('.');
        let Some(mut value) = parts.next().and_then(|name| self.scope_root(name)) else {
            return Ok(None);
        };
        for part in parts {
            let next = match value {
                Value::Table(table) => table.get(part).and_then(Value::from_toml),
                Value::Array(array) => {
                    let part = trim(part);
                    let part = part.strip_prefix('+').map_or(part, |s| s);
                    let digits = part.bytes().take_while(u8::is_ascii_digit).count();
                    part[..digits]
                        .parse::<usize>()
                        .ok()
                        .and_then(|index| array.get(index))
                        .and_then(Value::from_toml)
                }
                Value::ColorModes(name) => self.context.color(name, part).map(Value::text),
                Value::ToneModes(color) if matches!(part, "default" | "dark" | "light") => {
                    Some(Value::Text(Cow::Owned(color.to_hex())))
                }
                Value::Loop(index, total) => match part {
                    "index" => Some(Value::Number(index as f64)),
                    "first" => Some(Value::Bool(index == 0)),
                    "last" => Some(Value::Bool(index == total.saturating_sub(1))),
                    _ => None,
                },
                Value::Text(text) if text.len() >= 7 && text.starts_with('#') => {
                    if let Some(format) = Format::parse(part) {
                        let color = Color::from_hex(&text).map_err(|_| ())?;
                        return Ok(Some(Value::Text(Cow::Owned(format.color(color.into())))));
                    }
                    None
                }
                _ => None,
            };
            let Some(next) = next else { return Ok(None) };
            value = next;
        }
        Ok(Some(value))
    }

    fn expression(&mut self, expr: &Expression<'_>) -> Value<'a> {
        let opts = &self.context.options;
        let base = expr.base;
        let mut value = match base {
            "mode" => Value::text(&opts.default_mode),
            "closest_color" => Value::text(&opts.closest_color),
            "image" => Value::text(&opts.image_path),
            "config_dir" => Value::text(&opts.config_dir),
            "config_file" => Value::text(&opts.config_file),
            _ => match self.scoped(base) {
                Ok(Some(value)) => value,
                Err(()) => return self.invalid(base),
                Ok(None) => {
                    if let Some(fields) = base.strip_prefix("colors.") {
                        return self.color_expression(base, fields, &expr.filters);
                    }
                    if let Some(fields) = base.strip_prefix("palettes.") {
                        return self.palette_expression(base, fields, &expr.filters);
                    }
                    return placeholder(expr.raw);
                }
            },
        };
        for &filter in &expr.filters {
            if self.limit_exceeded {
                return Value::text("");
            }
            if is_string_filter(filter.name) {
                let remaining = MAX_RENDER_OUTPUT_BYTES.saturating_sub(self.filter_bytes);
                match string_filter(&value.as_text(), filter, remaining) {
                    Ok(rendered) => {
                        self.filter_bytes = self.filter_bytes.saturating_add(rendered.len());
                        value = Value::Text(Cow::Owned(rendered));
                    }
                    Err(()) => {
                        self.limit_exceeded = true;
                        self.error_count += 1;
                        return Value::text("");
                    }
                }
            } else if filter.name == "to_color" {
                if !matches!(value, Value::Text(_)) {
                    value = Value::Text(Cow::Owned(value.as_text().into_owned()));
                }
            } else if is_color_filter(filter.name) {
                match value
                    .to_color()
                    .and_then(|color| color_filter(color, filter))
                {
                    Ok(color) => value = Value::Color(color),
                    Err(()) => self.error_count += 1,
                }
            }
        }
        value
    }

    fn color_expression(&mut self, base: &str, fields: &str, filters: &[Filter<'_>]) -> Value<'a> {
        let mut parts = fields.split('.');
        if let (Some(name), Some(mode), Some(format), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        {
            if [name, mode, format]
                .into_iter()
                .all(|name| ident(name, true))
            {
                let Some(color) = self.context.color(name, mode) else {
                    self.error_count += 1;
                    return placeholder(&format!("UNKNOWN:{name}.{mode}"));
                };
                if let Ok(color) = Color::from_hex(color) {
                    return self.formatted(base, color, format, filters);
                }
            }
        }
        self.invalid(base)
    }

    fn palette_expression(
        &mut self,
        base: &str,
        fields: &str,
        filters: &[Filter<'_>],
    ) -> Value<'a> {
        let mut parts = fields.split('.');
        if let (Some(family), Some(tone), Some(format), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        {
            let tone = tone.strip_prefix('_').map_or(tone, |tone| tone);
            if ident(family, false)
                && ident(format, false)
                && !tone.is_empty()
                && tone.bytes().all(|b| b.is_ascii_digit())
            {
                let Some(palette) = self.context.palette_source(family) else {
                    self.error_count += 1;
                    return placeholder(&format!("UNKNOWN:{family}"));
                };
                if let Ok(tone) = tone.parse() {
                    return self.formatted(base, palette.tone(tone), format, filters);
                }
            }
        }
        self.invalid(base)
    }

    fn formatted(
        &mut self,
        base: &str,
        color: Color,
        format: &str,
        filters: &[Filter<'_>],
    ) -> Value<'a> {
        let mut color = RichColor::from(color);
        let format = Format::parse(format).unwrap_or(Format::Hex);
        for &filter in filters {
            if is_string_filter(filter.name) {
                let remaining = MAX_RENDER_OUTPUT_BYTES.saturating_sub(self.filter_bytes);
                return match string_filter(&format.color(color), filter, remaining) {
                    Ok(rendered) => {
                        self.filter_bytes = self.filter_bytes.saturating_add(rendered.len());
                        Value::Text(Cow::Owned(rendered))
                    }
                    Err(()) => {
                        self.limit_exceeded = true;
                        self.error_count += 1;
                        Value::text("")
                    }
                };
            }
            if is_color_filter(filter.name) {
                match color_filter(color, filter) {
                    Ok(next) => color = next,
                    Err(()) => return self.invalid(base),
                }
            }
        }
        Value::Text(Cow::Owned(format.color(color)))
    }

    fn invalid(&mut self, base: &str) -> Value<'a> {
        self.error_count += 1;
        placeholder(base)
    }
}

fn placeholder<'a>(expr: &str) -> Value<'a> {
    Value::Text(Cow::Owned(format!("{{{{{expr}}}}}")))
}

fn is_string_filter(name: &str) -> bool {
    matches!(
        name,
        "replace" | "lower_case" | "camel_case" | "pascal_case" | "snake_case" | "kebab_case"
    )
}

fn string_filter(value: &str, filter: Filter<'_>, max_bytes: usize) -> Result<String, ()> {
    match filter.name {
        "replace" => {
            if let Some((from, to)) = filter.arg.and_then(replace_args) {
                if !from.is_empty() {
                    let occurrences = value.matches(from).count();
                    let extra = to.len().saturating_sub(from.len());
                    let projected = value
                        .len()
                        .saturating_add(occurrences.saturating_mul(extra));
                    if projected > max_bytes {
                        return Err(());
                    }
                    return Ok(value.replace(from, to));
                }
            }
            if value.len() > max_bytes {
                return Err(());
            }
            Ok(value.to_owned())
        }
        "lower_case" => {
            if value.len() > max_bytes {
                return Err(());
            }
            Ok(value.to_ascii_lowercase())
        }
        name => {
            if value.len() > max_bytes {
                return Err(());
            }
            let mut words = word_parts(value).peekable();
            if words.peek().is_none() && matches!(name, "camel_case" | "pascal_case") {
                return Ok(value.to_owned());
            }
            let sep = match name {
                "snake_case" => "_",
                "kebab_case" => "-",
                _ => "",
            };
            let mut out = String::with_capacity(value.len());
            for (i, word) in words.enumerate() {
                if i != 0 {
                    out.push_str(sep);
                }
                for (pos, byte) in word.bytes().enumerate() {
                    let upper =
                        pos == 0 && (name == "pascal_case" || (name == "camel_case" && i > 0));
                    out.push(char::from(if upper {
                        byte.to_ascii_uppercase()
                    } else {
                        byte.to_ascii_lowercase()
                    }));
                }
            }
            if out.len() > max_bytes {
                return Err(());
            }
            Ok(out)
        }
    }
}

fn replace_args(arg: &str) -> Option<(&str, &str)> {
    let quote = arg.chars().next()?;
    if !matches!(quote, '\'' | '"') {
        return None;
    }
    let (from, tail) = arg[1..].split_once(quote)?;
    let tail = trim(trim(tail).strip_prefix(',')?);
    let (to, rest) = tail.strip_prefix(quote)?.split_once(quote)?;
    rest.is_empty().then_some((from, to))
}

fn word_parts(mut value: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        let start = value.bytes().position(|b| b.is_ascii_alphanumeric())?;
        value = &value[start..];
        let mut previous = 0u8;
        let end = value
            .bytes()
            .position(|byte| {
                let stop = !byte.is_ascii_alphanumeric()
                    || (previous.is_ascii_lowercase() && byte.is_ascii_uppercase());
                previous = byte;
                stop
            })
            .unwrap_or(value.len());
        let (word, rest) = value.split_at(end);
        value = rest;
        Some(word)
    })
}

fn is_color_filter(name: &str) -> bool {
    matches!(
        name,
        "blend"
            | "harmonize"
            | "grayscale"
            | "invert"
            | "set_alpha"
            | "set_lightness"
            | "set_hue"
            | "set_saturation"
            | "set_red"
            | "set_green"
            | "set_blue"
            | "lighten"
            | "darken"
            | "saturate"
            | "desaturate"
            | "auto_lightness"
            | "rotate_hue"
    )
}

fn color_filter(mut color: RichColor, filter: Filter<'_>) -> Result<RichColor, ()> {
    let Color { r, g, b } = color.rgb;
    match filter.name {
        "invert" => color.rgb = Color::new(255 - r, 255 - g, 255 - b),
        "grayscale" => {
            let gray =
                (0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b)).round() as i32;
            color.rgb = Color::new(gray, gray, gray);
        }
        "blend" | "harmonize" => {
            if let Some((target, amount)) = filter.arg.and_then(color_args) {
                let (h, s, l) = color.rgb.to_hsl();
                let diff = hue_delta(h, target.to_hsl().0);
                let delta = if filter.name == "blend" {
                    diff * amount.map_or(Ok(0.0), parse_number)?.clamp(0.0, 1.0)
                } else {
                    (diff.abs() * 0.5).min(15.0).copysign(diff)
                };
                color.rgb = Color::from_hsl((h + delta).rem_euclid(360.0), s, l);
            }
        }
        name => {
            let n = filter.number()?;
            match name {
                "set_alpha" => color.alpha = n.clamp(0.0, 1.0),
                "set_red" => color.rgb.r = n.round().clamp(0.0, 255.0) as i32,
                "set_green" => color.rgb.g = n.round().clamp(0.0, 255.0) as i32,
                "set_blue" => color.rgb.b = n.round().clamp(0.0, 255.0) as i32,
                _ => {
                    let (mut h, mut s, mut l) = color.rgb.to_hsl();
                    match name {
                        "set_hue" => h = n.rem_euclid(360.0),
                        "rotate_hue" => h = (h + n).rem_euclid(360.0),
                        "set_saturation" => s = n / 100.0,
                        "set_lightness" => l = n / 100.0,
                        "lighten" => l += n / 100.0,
                        "darken" => l -= n / 100.0,
                        "saturate" => s += n / 100.0,
                        "desaturate" => s -= n / 100.0,
                        "auto_lightness" => l += if l < 0.5 { n / 100.0 } else { -n / 100.0 },
                        _ => return Ok(color),
                    }
                    color.rgb = Color::from_hsl(h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
                }
            }
        }
    }
    Ok(color)
}

fn color_args(arg: &str) -> Option<(Color, Option<&str>)> {
    for (start, _) in arg.match_indices('#') {
        if let Some(hex) = arg.get(start..start + 7) {
            if let Ok(color) = Color::from_hex(hex) {
                let tail = &arg[start + 7..];
                let tail = tail.strip_prefix(['\'', '"']).map_or(tail, |tail| tail);
                let amount = trim(tail).strip_prefix(',').filter(|rest| !rest.is_empty());
                return Some((color, amount));
            }
        }
    }
    None
}

fn hue_delta(src: f64, target: f64) -> f64 {
    let diff = target - src;
    if diff > 180.0 {
        diff - 360.0
    } else if diff < -180.0 {
        diff + 360.0
    } else {
        diff
    }
}

impl TemplateContext {
    pub fn apply_custom_colors(
        &mut self,
        root: &toml::Table,
    ) -> Result<(), crate::color::ColorParseError> {
        let Some(custom) = root
            .get("config")
            .and_then(toml::Value::as_table)
            .and_then(|config| config.get("custom_colors"))
            .and_then(toml::Value::as_table)
        else {
            return Ok(());
        };
        let source = self
            .color("primary", "default")
            .or_else(|| self.color("source_color", "default"));
        let mut updates = ThemeData::new();
        for (name, value) in custom {
            let (dark, light, blend) = match value {
                toml::Value::String(color) => (color.as_str(), color.as_str(), true),
                toml::Value::Table(table) => {
                    let base = get_string(table, "color");
                    let dark = get_string(table, "color_dark");
                    let light = get_string(table, "color_light");
                    (
                        first_color([dark, base, light]),
                        first_color([light, base, dark]),
                        table.get("blend").and_then(toml::Value::as_bool) != Some(false),
                    )
                }
                _ => continue,
            };
            if dark.is_empty() {
                continue;
            }
            let target = if blend {
                source
                    .filter(|s| !s.is_empty())
                    .map(Color::from_hex)
                    .transpose()?
                    .map(|color| Hct::from_argb(color.to_argb()))
            } else {
                None
            };
            for (mode, hex, tones) in [
                ("dark", dark, [80, 20, 30, 90]),
                ("light", light, [40, 100, 90, 10]),
            ] {
                let mut hct = Hct::from_argb(Color::from_hex(hex)?.to_argb());
                if let Some(target) = target {
                    let delta = hue_delta(hct.hue(), target.hue());
                    let rotation = (delta.abs() * 0.5).min(15.0).copysign(delta);
                    hct = Hct::new(
                        (hct.hue() + rotation + 360.0) % 360.0,
                        hct.chroma(),
                        hct.tone(),
                    );
                }
                let (hue, chroma) = match self.options.scheme_type.as_str() {
                    "tonal-spot" => (hct.hue(), 36.0),
                    "fruit-salad" => ((hct.hue() - 50.0).rem_euclid(360.0), 48.0),
                    "rainbow" => (hct.hue(), 48.0),
                    "monochrome" => (hct.hue(), 0.0),
                    _ => (hct.hue(), hct.chroma()),
                };
                let palette = CamPalette { hue, chroma };
                let data = updates.entry(mode.to_owned()).or_default();
                data.insert(format!("{name}_source"), hex.to_owned());
                data.insert(format!("{name}_value"), hex.to_owned());
                for (key, tone) in [
                    name.clone(),
                    format!("on_{name}"),
                    format!("{name}_container"),
                    format!("on_{name}_container"),
                ]
                .into_iter()
                .zip(tones)
                {
                    data.insert(key, palette.tone(tone).to_hex());
                }
            }
        }
        for (mode, colors) in updates {
            self.theme_data.entry(mode).or_default().extend(colors);
        }
        Ok(())
    }
}

fn first_color(colors: [&str; 3]) -> &str {
    colors
        .into_iter()
        .find(|color| !color.is_empty())
        .map_or("", |color| color)
}

fn get_string<'a>(table: &'a toml::Table, key: &str) -> &'a str {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .map_or("", |s| s)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompareColorEntry {
    pub name: String,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateEntry {
    pub name: String,
    pub input_path: Option<PathBuf>,
    pub output_paths: Vec<PathBuf>,
    pub input_path_dynamic: String,
    pub output_path_dynamic: String,
    pub compare_to: String,
    pub colors_to_compare: Vec<CompareColorEntry>,
    pub pre_hook: String,
    pub post_hook: String,
    pub undo_hook: String,
    pub post_action: String,
    pub requires_path: Option<PathBuf>,
    pub gate_outputs_by_client_root: bool,
    pub index: i64,
    pub hook_async: bool,
}

impl TemplateEntry {
    pub fn should_skip_output(&self, output: &Path) -> bool {
        if let Some(required) = &self.requires_path {
            return !required.exists();
        }
        self.gate_outputs_by_client_root
            && infer_client_config_root(output).is_some_and(|root| !root.exists())
    }
}

pub fn parse_output_paths(value: Option<&toml::Value>) -> Vec<String> {
    match value {
        Some(toml::Value::String(s)) => vec![s.clone()],
        Some(toml::Value::Array(items)) => items
            .iter()
            .filter_map(toml::Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

pub fn parse_config_templates(
    root: &toml::Table,
    config_path: &Path,
    default_mode: &str,
    enabled: &HashSet<String>,
) -> Vec<TemplateEntry> {
    let Some(templates) = root.get("templates").and_then(toml::Value::as_table) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = templates
        .iter()
        .filter(|(name, _)| enabled.is_empty() || enabled.contains(*name))
        .filter_map(|(name, item)| {
            parse_config_entry(config_path, name, item.as_table()?, default_mode)
        })
        .collect();
    entries.sort_by(|a, b| a.index.cmp(&b.index).then_with(|| a.name.cmp(&b.name)));
    let mut roots_by_input = HashMap::<&Path, HashSet<PathBuf>>::new();
    for entry in &entries {
        if let Some(input) = &entry.input_path {
            roots_by_input.entry(input).or_default().extend(
                entry
                    .output_paths
                    .iter()
                    .filter_map(|p| infer_client_config_root(p)),
            );
        }
    }
    let gated: HashSet<_> = roots_by_input
        .into_iter()
        .filter(|(_, roots)| roots.len() > 1)
        .map(|(input, _)| input.to_owned())
        .collect();
    for entry in &mut entries {
        entry.gate_outputs_by_client_root = entry
            .input_path
            .as_ref()
            .is_some_and(|path| gated.contains(path));
    }
    entries
}

fn parse_config_entry(
    config_path: &Path,
    name: &str,
    table: &toml::Table,
    mode: &str,
) -> Option<TemplateEntry> {
    let input_mode = table
        .get("input_path_modes")
        .and_then(toml::Value::as_table)
        .and_then(|modes| Some((modes.get("dark")?.as_str()?, modes.get("light")?.as_str()?)));
    let input = input_mode.map_or_else(
        || get_string(table, "input_path"),
        |(dark, light)| if mode == "light" { light } else { dark },
    );
    let input_path_dynamic = get_string(table, "input_path_dynamic").to_owned();
    if input.is_empty() && input_path_dynamic.is_empty() {
        return None;
    }
    let colors_to_compare = table
        .get("colors_to_compare")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let table = item.as_table()?;
            Some(CompareColorEntry {
                name: table.get("name")?.as_str()?.to_owned(),
                color: table.get("color")?.as_str()?.to_owned(),
            })
        })
        .collect();
    Some(TemplateEntry {
        name: name.to_owned(),
        input_path: (!input.is_empty()).then(|| resolve_config_path(config_path, input)),
        output_paths: parse_output_paths(table.get("output_path"))
            .iter()
            .map(|p| resolve_config_path(config_path, p))
            .collect(),
        input_path_dynamic,
        output_path_dynamic: get_string(table, "output_path_dynamic").to_owned(),
        compare_to: get_string(table, "compare_to").to_owned(),
        colors_to_compare,
        pre_hook: get_string(table, "pre_hook").to_owned(),
        post_hook: get_string(table, "post_hook").to_owned(),
        undo_hook: get_string(table, "undo_hook").to_owned(),
        post_action: get_string(table, "post_action").to_owned(),
        requires_path: table
            .get("requires_path")
            .and_then(toml::Value::as_str)
            .map(|p| resolve_config_path(config_path, p)),
        gate_outputs_by_client_root: false,
        index: table
            .get("index")
            .and_then(toml::Value::as_integer)
            .unwrap_or(0),
        hook_async: table.get("hook_async").and_then(toml::Value::as_bool) != Some(false),
    })
}

const XDG_BASES: [(&str, &str); 4] = [
    ("XDG_CONFIG_HOME", ".config"),
    ("XDG_DATA_HOME", ".local/share"),
    ("XDG_STATE_HOME", ".local/state"),
    ("XDG_CACHE_HOME", ".cache"),
];

fn path_tail<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    let tail = path.strip_prefix(prefix)?;
    if tail.is_empty() {
        Some(tail)
    } else {
        tail.strip_prefix('/')
    }
}

fn xdg_path(path: &str) -> Option<(&'static str, &'static str, &str)> {
    let path = path.strip_prefix('$')?;
    XDG_BASES
        .iter()
        .find_map(|&(var, default)| Some((var, default, path_tail(path, var)?)))
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

pub fn expand_template_path(path: &str) -> PathBuf {
    let base_and_tail = if let Some((var, default, tail)) = xdg_path(path) {
        env::var_os(var)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|home| home.join(default)))
            .zip(Some(tail))
    } else {
        path_tail(path, "~").and_then(|tail| home_dir().map(|home| (home, tail)))
    };
    if let Some((base, tail)) = base_and_tail {
        if tail.is_empty() {
            base
        } else {
            base.join(tail.trim_start_matches('/'))
        }
    } else {
        PathBuf::from(path)
    }
}

pub fn display_template_path(path: &str) -> String {
    if let Some((_, default, tail)) = xdg_path(path) {
        return if tail.is_empty() {
            format!("~/{default}")
        } else {
            format!("~/{default}/{tail}")
        };
    }
    if let Some(home) = home_dir().and_then(|p| p.into_os_string().into_string().ok()) {
        if let Some(tail) = path_tail(path, &home) {
            return if tail.is_empty() {
                "~".into()
            } else {
                format!("~/{tail}")
            };
        }
    }
    path.to_owned()
}

pub fn resolve_config_path(config_path: &Path, path: &str) -> PathBuf {
    let expanded = expand_template_path(path);
    if expanded.is_absolute() {
        expanded
    } else {
        config_path
            .parent()
            .map_or_else(|| expanded.clone(), |p| p.join(&expanded))
    }
}

pub fn dynamic_paths<'a>(
    config_path: &'a Path,
    stdout: &'a str,
) -> impl Iterator<Item = PathBuf> + 'a {
    stdout
        .lines()
        .map(trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
        .map(move |s| resolve_config_path(config_path, s))
}

pub fn infer_client_config_root(output: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let mut components = output.components();
    let mut root = PathBuf::new();
    while let Some(component) = components.next() {
        root.push(component);
        if component == Component::Normal(".var".as_ref()) {
            let mut lookahead = components.clone();
            if lookahead.next() == Some(Component::Normal("app".as_ref())) {
                if let (Some(id), Some(Component::Normal(config))) =
                    (lookahead.next(), lookahead.next())
                {
                    if config == "config" {
                        return Some(root.join("app").join(id).join("config"));
                    }
                }
            }
        }
    }
    let themes = output
        .ancestors()
        .skip(1)
        .find(|p| p.file_name().is_some_and(|n| n == "themes"))?;
    let parent = themes.parent()?;
    for candidate in parent.ancestors().take(2) {
        if candidate.file_name().is_some_and(|n| n == "extensions") {
            return candidate.parent().map(Path::to_owned);
        }
    }
    Some(parent.to_owned())
}

pub fn find_closest_color<'a>(
    target: &str,
    candidates: &'a [CompareColorEntry],
) -> Option<&'a str> {
    let lab = rgb_to_lab(Color::from_hex(target).ok()?);
    candidates
        .iter()
        .filter_map(|entry| {
            let color = Color::from_hex(&entry.color).ok()?;
            let distance = lab
                .into_iter()
                .zip(rgb_to_lab(color))
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>();
            Some((entry.name.as_str(), distance))
        })
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(name, _)| name)
}

fn rgb_to_lab(color: Color) -> [f64; 3] {
    let [r, g, b] = [color.r, color.g, color.b].map(|c| {
        let n = f64::from(c) / 255.0;
        if n <= 0.04045 {
            n / 12.92
        } else {
            ((n + 0.055) / 1.055).powf(2.4)
        }
    });
    let [x, y, z] = [
        (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) * 100.0 / 95.047,
        0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b,
        (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) * 100.0 / 108.883,
    ]
    .map(|t| {
        if t > 0.008_856 {
            t.cbrt()
        } else {
            (903.3 * t + 16.0) / 116.0
        }
    });
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

#[cfg(test)]
mod output_tests {
    use super::*;

    #[test]
    fn file_output_is_written_once_and_then_preserved_when_unchanged() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let input = dir.path().join("input.tmpl");
        let output = dir.path().join("output.conf");
        fs::write(&input, "{{ colors.surface.default.hex }}\n").expect("input");
        let context = TemplateContext::new(
            HashMap::from([(
                "dark".into(),
                HashMap::from([("surface".into(), "#123456".into())]),
            )]),
            RenderOptions::default(),
        );
        context.render_file(&input, &output).expect("first render");
        let before = fs::metadata(&output)
            .expect("output")
            .modified()
            .expect("modified time");
        context
            .render_file(&input, &output)
            .expect("unchanged render");
        assert_eq!(
            fs::read_to_string(output).expect("rendered output"),
            "#123456\n"
        );
        assert_eq!(
            fs::metadata(dir.path().join("output.conf"))
                .expect("output")
                .modified()
                .expect("modified time"),
            before
        );
    }

    #[test]
    fn template_bounds_prevent_range_nesting_and_negative_hue_hazards() {
        let context = TemplateContext::new(
            HashMap::from([(
                "dark".into(),
                HashMap::from([("primary".into(), "#ff0000".into())]),
            )]),
            RenderOptions::default(),
        );

        let huge_range =
            context.render("<* for i in -2147483648..2147483647 *>{{ i }}<* endfor *>");
        assert!(huge_range.error_count > 0);
        assert!(huge_range.text.is_empty());

        let deep_if = format!(
            "{}x{}",
            "<* if mode *>".repeat(MAX_PARSE_DEPTH + 10),
            "<* endif *>".repeat(MAX_PARSE_DEPTH + 10)
        );
        let parsed = parse_template(&deep_if);
        assert!(parsed.error_count() > 0);

        let neg_hue = context.render("{{ colors.primary.default.hex | set_hue: -720 }}");
        assert_eq!(neg_hue.error_count, 0);
        assert_eq!(neg_hue.text, "#ff0000");

        let nested_step_bomb = context
            .render("<* for a in 0..500 *><* for b in 0..500 *>{{ a }}<* endfor *><* endfor *>");
        assert!(nested_step_bomb.error_count > 0);

        let grow = "a".repeat(256);
        let replace_bomb = context.render(&format!(
            "{{{{ mode | replace: 'd', '{grow}' | replace: 'a', '{grow}' | replace: 'a', '{grow}' }}}}"
        ));
        assert!(replace_bomb.error_count > 0);
        assert!(replace_bomb.text.len() <= MAX_RENDER_OUTPUT_BYTES);
    }
}
