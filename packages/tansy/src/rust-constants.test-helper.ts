import { readdirSync, readFileSync } from "node:fs";

/**
 * Reads constant declarations out of Rust (and private TypeScript) source, and
 * literals at named TypeScript sites, so tests can pin a TypeScript wire limit or
 * default to the Rust value it mirrors. Dev-only: nothing in the package entry
 * reaches this file.
 *
 * Expressions are evaluated by a small whitelisted grammar, never `eval`: integer
 * and float literals (`_` separators, `0x`/`0b`, type suffixes), `+ - * / % << >>`,
 * unary minus, parentheses, `as` casts to primitive numeric types, `"…".len()`,
 * `.div_ceil(n)`, `u32::MAX`-style bounds that fit a safe integer, struct literals
 * with numeric fields (`crate::Color { r: 0, … }`) and a newtype's `Self(…)`.
 * Anything else, a reference to another constant included, throws an error naming
 * the constant, so a renamed declaration or a new expression form fails loudly
 * instead of skipping. TypeScript declarations use the same grammar with `**` and
 * `.length` in place of the Rust-only forms.
 */

/** An evaluated constant: a number, or a struct literal's numeric fields by name. */
export type ConstantValue = number | Readonly<Record<string, number>>;

/** The repository root, so rows can name files the way the repository does. */
const ROOT = new URL("../../../", import.meta.url);

/** Reads a repository file by its root-relative path. */
export function readRepoFile(path: string): string {
  return readFileSync(new URL(path, ROOT), "utf8");
}

/** The value of `const <name>` declared exactly once in the Rust file at `path`. */
export function readRustConstant(path: string, name: string): ConstantValue {
  return rustConstant(readRepoFile(path), name, path);
}

/**
 * The value of the field `field` in the struct literal of `impl Default for <type>`,
 * declared exactly once in the Rust file at `path`.
 */
export function readRustDefault(
  path: string,
  type: string,
  field: string,
): number {
  return rustDefaultField(readRepoFile(path), type, field, path);
}

/**
 * The value of the module-private `const <name>` declared exactly once across the
 * package's production `src/*.ts` files (not tests, test helpers or typechecks), so
 * moving a constant between modules keeps the pin while renaming it fails.
 */
export function readPackageConstant(name: string): ConstantValue {
  const directory = new URL("./", import.meta.url);
  const pattern = declaration(name, "typescript");
  const hits = readdirSync(directory)
    .filter(
      (file) =>
        file.endsWith(".ts") &&
        !/\.(test|test-helper|typecheck|d)\.ts$/.test(file),
    )
    .flatMap((file) => {
      const source = readFileSync(new URL(file, directory), "utf8");
      return [...source.matchAll(pattern)].map((match) => ({
        file,
        source,
        end: (match.index ?? 0) + match[0].length,
      }));
    });
  const [hit, ...rest] = hits;
  if (hit === undefined || rest.length > 0)
    throw new Error(
      `expected one TypeScript declaration of ${name} in packages/tansy/src, found ${hits.length}${hits.length ? `: ${hits.map(({ file }) => file).join(", ")}` : ""}`,
    );
  return evaluateAt(hit.source, hit.end, name, `src/${hit.file}`, "typescript");
}

/**
 * The literal that the package's production file `file` (such as `menu-bar.ts`)
 * writes at `site`, for a limit a shipped module keeps as a literal because an
 * imported name would cost app bundles bytes. See `packageLiteral`.
 */
export function readPackageLiteral(file: string, site: RegExp): number {
  const source = readFileSync(new URL(file, import.meta.url), "utf8");
  return packageLiteral(source, site, `src/${file}`);
}

/**
 * The value of the expression in `site`'s first capture group, where `site` matches
 * `source` exactly once. The capture is evaluated by the TypeScript grammar and
 * must be a number, so a site rewritten past its pattern, or to a name, fails by
 * its pattern instead of passing unchecked.
 */
export function packageLiteral(
  source: string,
  site: RegExp,
  origin: string,
): number {
  const hits = [
    ...source.matchAll(new RegExp(site, `${site.flags.replace("g", "")}g`)),
  ];
  const [hit, ...rest] = hits;
  if (hit === undefined || rest.length > 0)
    throw new Error(
      `expected one match of ${site} in ${origin}, found ${hits.length}`,
    );
  const expression = hit[1];
  if (expression === undefined)
    throw new Error(`${site} captures no expression`);
  const parser = new Parser(
    `${expression};`,
    0,
    String(site),
    origin,
    "typescript",
  );
  const value = parser.expression();
  parser.expectOneOf([";"]);
  if (value.kind !== "number")
    throw parser.error(`evaluates to a ${value.kind}, not a number`);
  return value.value;
}

/**
 * The value of `const <name>` declared exactly once in Rust `source`. A name of the
 * form `Type::NAME` is an associated constant, looked up only inside the
 * `impl Type { … }` blocks.
 */
export function rustConstant(
  source: string,
  name: string,
  origin: string,
): ConstantValue {
  const [type, associated, ...extra] = name.split("::");
  if (type === undefined || extra.length > 0)
    throw new Error(`unsupported constant name ${name}`);
  const regions =
    associated === undefined
      ? [{ start: 0, end: source.length }]
      : implBlocks(source, `impl ${type}`);
  const pattern = declaration(associated ?? type, "rust");
  const hits = regions.flatMap(({ start, end }) =>
    [...source.slice(start, end).matchAll(pattern)].map(
      (match) => start + (match.index ?? 0) + match[0].length,
    ),
  );
  const [hit, ...rest] = hits;
  if (hit === undefined || rest.length > 0)
    throw new Error(
      `expected one Rust declaration of ${name} in ${origin}, found ${hits.length}`,
    );
  return evaluateAt(source, hit, name, origin, "rust");
}

/** The numeric value of `field` in Rust `source`'s `impl Default for <type>`. */
export function rustDefaultField(
  source: string,
  type: string,
  field: string,
  origin: string,
): number {
  const impls = implBlocks(source, `impl Default for ${type}`);
  const [impl, ...rest] = impls;
  if (impl === undefined || rest.length > 0)
    throw new Error(
      `expected one \`impl Default for ${type}\` in ${origin}, found ${impls.length}`,
    );
  const body = source.slice(impl.start, impl.end);
  const fields = [...body.matchAll(new RegExp(`^\\s+${field}:`, "gm"))];
  const [hit, ...more] = fields;
  if (hit === undefined || more.length > 0)
    throw new Error(
      `expected one \`${field}:\` in \`impl Default for ${type}\` in ${origin}, found ${fields.length}`,
    );
  const parser = new Parser(
    source,
    impl.start + (hit.index ?? 0) + hit[0].length,
    `${type}::default().${field}`,
    origin,
    "rust",
  );
  const value = parser.expression();
  parser.expectOneOf([",", "}"]);
  if (value.kind !== "number")
    throw parser.error(`expected a number, found a ${value.kind}`);
  return value.value;
}

/**
 * The bodies of every top-level block whose header line is exactly `<header> {`.
 * rustfmt puts an item's closing brace in column zero, so a body ends at the first
 * such brace.
 */
function implBlocks(
  source: string,
  header: string,
): { start: number; end: number }[] {
  const escaped = header.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return [...source.matchAll(new RegExp(`^${escaped} \\{$`, "gm"))].map(
    (match) => {
      const start = (match.index ?? 0) + match[0].length;
      const end = source.indexOf("\n}", start);
      return { start, end: end === -1 ? source.length : end };
    },
  );
}

/** Evaluates TypeScript `const <name> = <expression>;` text, for helper tests. */
export function typescriptConstant(
  source: string,
  name: string,
  origin: string,
): ConstantValue {
  const hits = [...source.matchAll(declaration(name, "typescript"))];
  const [hit, ...rest] = hits;
  if (hit === undefined || rest.length > 0)
    throw new Error(
      `expected one TypeScript declaration of ${name} in ${origin}, found ${hits.length}`,
    );
  return evaluateAt(
    source,
    (hit.index ?? 0) + hit[0].length,
    name,
    origin,
    "typescript",
  );
}

/**
 * The text of `const <name>` declared exactly once in `source`, whose whole expression
 * is one string literal without escapes: for names, such as file names, that both
 * languages spell. Kept apart from the numeric reader, which refuses a string.
 */
export function stringConstant(
  source: string,
  name: string,
  origin: string,
  dialect: Dialect,
): string {
  const hits = [...source.matchAll(declaration(name, dialect))];
  const [hit, ...rest] = hits;
  if (hit === undefined || rest.length > 0)
    throw new Error(
      `expected one ${dialect === "rust" ? "Rust" : "TypeScript"} declaration of ${name} in ${origin}, found ${hits.length}`,
    );
  const parser = new Parser(
    source,
    (hit.index ?? 0) + hit[0].length,
    name,
    origin,
    dialect,
  );
  const value = parser.expression();
  parser.expectOneOf([";"]);
  if (value.kind !== "string")
    throw parser.error(`evaluates to a ${value.kind}, not a string`);
  return value.text;
}

export type Dialect = "rust" | "typescript";

/**
 * Matches a declaration at the start of a line, through its type annotation and
 * `=`: Rust needs a type (`pub(crate) const NAME: usize =`, associated consts are
 * indented), TypeScript may omit it.
 */
function declaration(name: string, dialect: Dialect): RegExp {
  return dialect === "rust"
    ? new RegExp(
        `^[ \\t]*(?:pub(?:\\([a-z:_ ]+\\))?[ \\t]+)?const[ \\t]+${name}[ \\t]*:[^=;]*=`,
        "gm",
      )
    : new RegExp(`^(?:export[ \\t]+)?const[ \\t]+${name}\\b[^=;]*=`, "gm");
}

function evaluateAt(
  source: string,
  offset: number,
  name: string,
  origin: string,
  dialect: Dialect,
): ConstantValue {
  const parser = new Parser(source, offset, name, origin, dialect);
  const value = parser.expression();
  parser.expectOneOf([";"]);
  if (value.kind === "number") return value.value;
  if (value.kind === "struct") return value.fields;
  throw parser.error(`evaluates to a ${value.kind}, not a number or struct`);
}

type Value =
  | { readonly kind: "number"; readonly value: number; readonly float: boolean }
  | { readonly kind: "string"; readonly text: string }
  | { readonly kind: "struct"; readonly fields: Record<string, number> };

type Token =
  | { readonly kind: "number"; readonly value: number; readonly float: boolean }
  | { readonly kind: "string"; readonly text: string }
  | { readonly kind: "word"; readonly text: string }
  | { readonly kind: "symbol"; readonly text: string };

const INTEGER_TYPES = new Map<string, { min: number; max: number }>([
  ["u8", { min: 0, max: 255 }],
  ["u16", { min: 0, max: 65_535 }],
  ["u32", { min: 0, max: 4_294_967_295 }],
  ["i8", { min: -128, max: 127 }],
  ["i16", { min: -32_768, max: 32_767 }],
  ["i32", { min: -2_147_483_648, max: 2_147_483_647 }],
  // Wider types are listed so casts to them parse; their MIN/MAX are not safe
  // integers, so `::MAX` on them is rejected rather than rounded.
  ["u64", { min: 0, max: Number.POSITIVE_INFINITY }],
  ["u128", { min: 0, max: Number.POSITIVE_INFINITY }],
  ["usize", { min: 0, max: Number.POSITIVE_INFINITY }],
  ["i64", { min: Number.NEGATIVE_INFINITY, max: Number.POSITIVE_INFINITY }],
  ["i128", { min: Number.NEGATIVE_INFINITY, max: Number.POSITIVE_INFINITY }],
  ["isize", { min: Number.NEGATIVE_INFINITY, max: Number.POSITIVE_INFINITY }],
]);

const FLOAT_TYPES = new Set(["f32", "f64"]);

/** Longest first; `**` exists only in TypeScript, where it is exponentiation. */
const SYMBOLS: Readonly<Record<Dialect, readonly string[]>> = {
  rust: ["<<", ">>", "::", ..."+-*/%(){},:;."],
  typescript: ["<<", ">>", "**", ..."+-*/%(),;."],
};

/** A recursive-descent evaluator over one declaration's expression. */
class Parser {
  private position: number;
  private lookahead: Token | undefined;

  constructor(
    private readonly source: string,
    offset: number,
    private readonly name: string,
    private readonly origin: string,
    private readonly dialect: Dialect,
  ) {
    this.position = offset;
  }

  error(message: string): Error {
    return new Error(`${this.name} in ${this.origin}: ${message}`);
  }

  /** expression := shift */
  expression(): Value {
    return this.shift();
  }

  expectOneOf(symbols: readonly string[]): void {
    const token = this.next();
    if (token.kind !== "symbol" || !symbols.includes(token.text))
      throw this.error(
        `expected ${symbols.map((symbol) => `\`${symbol}\``).join(" or ")}, found ${describe(token)}`,
      );
  }

  private shift(): Value {
    let left = this.additive();
    for (;;) {
      const operator = this.symbol(["<<", ">>"]);
      if (operator === undefined) return left;
      const right = this.integer(this.additive(), operator);
      const base = this.integer(left, operator);
      if (right < 0 || right > 63) throw this.error(`shift by ${right}`);
      left = this.checked(
        operator === "<<" ? base * 2 ** right : Math.floor(base / 2 ** right),
        false,
      );
    }
  }

  private additive(): Value {
    let left = this.multiplicative();
    for (;;) {
      const operator = this.symbol(["+", "-"]);
      if (operator === undefined) return left;
      const right = this.numeric(this.multiplicative(), operator);
      const base = this.numeric(left, operator);
      left = this.checked(
        operator === "+" ? base.value + right.value : base.value - right.value,
        base.float || right.float,
      );
    }
  }

  private multiplicative(): Value {
    let left = this.cast();
    for (;;) {
      const operator = this.symbol(["*", "/", "%"]);
      if (operator === undefined) return left;
      const right = this.numeric(this.cast(), operator);
      const base = this.numeric(left, operator);
      // TypeScript numbers never truncate on division.
      const float = base.float || right.float || this.dialect === "typescript";
      if (operator !== "*" && !float && right.value === 0)
        throw this.error("division by zero");
      const result =
        operator === "*"
          ? base.value * right.value
          : operator === "%"
            ? base.value % right.value
            : float
              ? base.value / right.value
              : Math.trunc(base.value / right.value);
      left = this.checked(result, float);
    }
  }

  /** unary := "-" unary | power */
  private unary(): Value {
    if (this.symbol(["-"]) === undefined) return this.power();
    const operand = this.numeric(this.unary(), "-");
    return this.checked(-operand.value, operand.float);
  }

  /** power := postfix ("**" unary)?, TypeScript only; right-associative like JS. */
  private power(): Value {
    const base = this.postfix();
    if (this.dialect !== "typescript" || this.symbol(["**"]) === undefined)
      return base;
    const exponent = this.numeric(this.unary(), "**");
    const operand = this.numeric(base, "**");
    return this.checked(operand.value ** exponent.value, true);
  }

  /** cast := unary ("as" numeric-type)*, Rust only; unary minus binds tighter. */
  private cast(): Value {
    let value = this.unary();
    while (this.dialect === "rust" && this.word("as")) {
      const type = this.next();
      const operand = this.numeric(value, "as");
      if (type.kind === "word" && FLOAT_TYPES.has(type.text))
        value = this.checked(operand.value, true);
      else if (type.kind === "word" && INTEGER_TYPES.has(type.text)) {
        const range = INTEGER_TYPES.get(type.text);
        if (
          !Number.isInteger(operand.value) ||
          range === undefined ||
          operand.value < range.min ||
          operand.value > range.max
        )
          throw this.error(`\`as ${type.text}\` would change ${operand.value}`);
        value = this.checked(operand.value, false);
      } else throw this.error(`cannot cast to ${describe(type)}`);
    }
    return value;
  }

  /** postfix := primary ("." "len" "(" ")" | "." "div_ceil" "(" expression ")")* */
  private postfix(): Value {
    let value = this.primary();
    while (this.symbol(["."]) !== undefined) {
      const method = this.next();
      if (
        method.kind === "word" &&
        method.text === "len" &&
        this.dialect === "rust"
      ) {
        this.expectOneOf(["("]);
        this.expectOneOf([")"]);
        if (value.kind !== "string")
          throw this.error(`\`.len()\` on a ${value.kind}`);
        // Rust's str::len counts UTF-8 bytes.
        value = this.checked(
          new TextEncoder().encode(value.text).length,
          false,
        );
      } else if (
        method.kind === "word" &&
        method.text === "length" &&
        this.dialect === "typescript"
      ) {
        if (value.kind !== "string")
          throw this.error(`\`.length\` on a ${value.kind}`);
        // JavaScript's String#length counts UTF-16 code units.
        value = this.checked(value.text.length, false);
      } else if (
        method.kind === "word" &&
        method.text === "div_ceil" &&
        this.dialect === "rust"
      ) {
        this.expectOneOf(["("]);
        const divisor = this.integer(this.expression(), "div_ceil");
        this.expectOneOf([")"]);
        const dividend = this.integer(value, "div_ceil");
        if (divisor <= 0 || dividend < 0)
          throw this.error(`div_ceil(${dividend}, ${divisor})`);
        value = this.checked(Math.ceil(dividend / divisor), false);
      } else throw this.error(`unsupported method ${describe(method)}`);
    }
    return value;
  }

  private primary(): Value {
    const token = this.next();
    if (token.kind === "number" || token.kind === "string") return token;
    if (token.kind === "symbol" && token.text === "(") {
      const value = this.expression();
      this.expectOneOf([")"]);
      return value;
    }
    if (token.kind === "word") return this.path(token.text);
    throw this.error(`unexpected ${describe(token)}`);
  }

  /** A path: an integer type's `MIN`/`MAX`, or a struct literal's type. */
  private path(first: string): Value {
    const segments = [first];
    while (this.symbol(["::"]) !== undefined) {
      const segment = this.next();
      if (segment.kind !== "word")
        throw this.error(`unexpected ${describe(segment)} in a path`);
      segments.push(segment.text);
    }
    const [type, bound, ...rest] = segments;
    const range = type === undefined ? undefined : INTEGER_TYPES.get(type);
    if (
      this.dialect === "rust" &&
      range !== undefined &&
      (bound === "MAX" || bound === "MIN") &&
      rest.length === 0
    ) {
      const value = bound === "MAX" ? range.max : range.min;
      if (!Number.isSafeInteger(value))
        throw this.error(`${type}::${bound} is not a safe integer`);
      return this.checked(value, false);
    }
    if (this.dialect === "rust" && this.symbol(["{"]) !== undefined)
      return this.struct();
    // A newtype's own constructor inside its impl, as in `Self(1.0)`.
    if (
      this.dialect === "rust" &&
      segments.length === 1 &&
      first === "Self" &&
      this.symbol(["("]) !== undefined
    ) {
      const value = this.expression();
      this.expectOneOf([")"]);
      return value;
    }
    throw this.error(
      `references \`${segments.join("::")}\`; only literal expressions are supported`,
    );
  }

  /** struct := "{" (field ":" expression ","?)* "}" with numeric fields. */
  private struct(): Value {
    const fields: Record<string, number> = {};
    while (this.symbol(["}"]) === undefined) {
      const field = this.next();
      if (field.kind !== "word")
        throw this.error(`expected a field name, found ${describe(field)}`);
      this.expectOneOf([":"]);
      const value = this.expression();
      if (value.kind !== "number")
        throw this.error(`field ${field.text} is a ${value.kind}`);
      if (field.text in fields)
        throw this.error(`field ${field.text} appears twice`);
      fields[field.text] = value.value;
      if (this.symbol([","]) === undefined) {
        this.expectOneOf(["}"]);
        break;
      }
    }
    return { kind: "struct", fields };
  }

  private numeric(
    value: Value,
    operator: string,
  ): { value: number; float: boolean } {
    if (value.kind !== "number")
      throw this.error(`\`${operator}\` on a ${value.kind}`);
    return value;
  }

  private integer(value: Value, operator: string): number {
    const operand = this.numeric(value, operator);
    if (operand.float) throw this.error(`\`${operator}\` on a float`);
    return operand.value;
  }

  /** Every intermediate stays exact: integers must be safe, floats finite. */
  private checked(value: number, float: boolean): Value {
    if (float ? !Number.isFinite(value) : !Number.isSafeInteger(value))
      throw this.error(`${value} is outside exact arithmetic`);
    return { kind: "number", value, float };
  }

  private symbol(symbols: readonly string[]): string | undefined {
    const token = this.peek();
    if (token.kind !== "symbol" || !symbols.includes(token.text))
      return undefined;
    this.lookahead = undefined;
    return token.text;
  }

  private word(text: string): boolean {
    const token = this.peek();
    if (token.kind !== "word" || token.text !== text) return false;
    this.lookahead = undefined;
    return true;
  }

  private next(): Token {
    const token = this.peek();
    this.lookahead = undefined;
    return token;
  }

  private peek(): Token {
    this.lookahead ??= this.scan();
    return this.lookahead;
  }

  /** Scans one token, skipping whitespace and comments. */
  private scan(): Token {
    const rest = this.source.slice(this.position);
    const skipped =
      /^(?:\s+|\/\/[^\n]*|\/\*[\s\S]*?\*\/)*/.exec(rest)?.[0] ?? "";
    const text = rest.slice(skipped.length);
    this.position += skipped.length;
    const number =
      /^(?:0x[\da-f_]+|0b[01_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:e[+-]?\d+)?)(?:u8|u16|u32|u64|u128|usize|i8|i16|i32|i64|i128|isize|f32|f64)?(?![\w.])/i.exec(
        text,
      )?.[0];
    if (number !== undefined) {
      this.position += number.length;
      return this.number(number);
    }
    const string = /^"((?:[^"\\]|\\.)*)"/.exec(text);
    if (string !== null) {
      this.position += string[0].length;
      const body = string[1] ?? "";
      if (body.includes("\\"))
        throw this.error("escapes in string literals are not supported");
      return { kind: "string", text: body };
    }
    const word = /^[A-Za-z_]\w*/.exec(text)?.[0];
    if (word !== undefined) {
      this.position += word.length;
      return { kind: "word", text: word };
    }
    const symbol = SYMBOLS[this.dialect].find((candidate) =>
      text.startsWith(candidate),
    );
    if (symbol !== undefined) {
      this.position += symbol.length;
      return { kind: "symbol", text: symbol };
    }
    throw this.error(
      text.length === 0
        ? "unexpected end of source"
        : `unsupported character ${JSON.stringify(text[0])}`,
    );
  }

  private number(literal: string): Token {
    const suffix =
      /(u8|u16|u32|u64|u128|usize|i8|i16|i32|i64|i128|isize|f32|f64)$/i.exec(
        literal,
      )?.[0] ?? "";
    const digits = literal
      .slice(0, literal.length - suffix.length)
      .replaceAll("_", "");
    if (this.dialect === "typescript" && suffix !== "")
      throw this.error(`type suffix in ${literal}`);
    const radix = /^0x/i.test(digits) ? 16 : /^0b/i.test(digits) ? 2 : 10;
    const float =
      FLOAT_TYPES.has(suffix) || (radix === 10 && /[.e]/i.test(digits));
    const value =
      radix === 10 ? Number(digits) : Number.parseInt(digits.slice(2), radix);
    if (float ? !Number.isFinite(value) : !Number.isSafeInteger(value))
      throw this.error(`literal ${literal} is outside exact arithmetic`);
    return { kind: "number", value, float };
  }
}

function describe(token: Token): string {
  switch (token.kind) {
    case "number":
      return `number ${token.value}`;
    case "string":
      return "a string literal";
    case "word":
    case "symbol":
      return `\`${token.text}\``;
  }
}
