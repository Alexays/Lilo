// Reads the tables of the app's Rust sources that the website and the documentation show.
// Plain Node loads this file by stripping its types.

export interface RustCall {
  args: RustValue[];
  fields: Record<string, RustValue>;
  name: string;
}

export type RustValue = string | number | RustValue[] | RustCall;

/** The value of the `static` or `const` named `name`: anything but nested literals throws, with its line. */
export const readTable = (
  source: string,
  name: string,
  file: string
): RustValue[] => {
  const declared = new RegExp(
    `^(?:pub(?:\\([^)]*\\))? )?(?:static|const) ${name}: [^=]+= `,
    "mu"
  ).exec(source);

  let at = declared ? declared.index + declared[0].length : 0;

  const fail = (message: string): never => {
    const line = source.slice(0, at).split("\n").length;
    throw new Error(
      `${file}:${line}: ${message} (at "${source.slice(at, at + 40).split("\n")[0]}")`
    );
  };

  /** Moves past spaces, comments and references, then past `pattern`, whose match it returns. */
  const take = (pattern: RegExp) => {
    at += /^(?:\s|&|\/\/[^\n]*)*/u.exec(source.slice(at))?.[0].length ?? 0;
    const found = pattern.exec(source.slice(at));
    at += found?.[0].length ?? 0;

    return found;
  };

  const list = (close: RegExp, item: () => void) => {
    while (!take(close)) {
      item();

      if (!take(/^,/u)) {
        if (!take(close)) {
          fail("expected a comma or the end of the list");
        }

        return;
      }
    }
  };

  const value = (): RustValue => {
    const raw = take(/^r#"([\s\S]*?)"#/u);

    if (raw) {
      return raw[1];
    }

    const text = take(/^"((?:[^"\\]|\\.)*)"/u);

    if (text) {
      return text[1].replaceAll(
        /\\(?:u\{([\dA-Fa-f]+)\}|([\s\S]))/gu,
        (escape: string, code?: string, char?: string) => {
          if (code) {
            return String.fromCodePoint(Number.parseInt(code, 16));
          }

          return char === '"' || char === "\\"
            ? char
            : fail(`unknown escape ${escape}`);
        }
      );
    }

    const number = take(/^(?:0x[\dA-Fa-f_]+|\d[\d_]*)/u);

    if (number) {
      return Number(number[0].replaceAll("_", ""));
    }

    const items: RustValue[] = [];

    const collect = (close: RegExp) => {
      list(close, () => items.push(value()));

      return items;
    };

    if (take(/^\[/u)) {
      return collect(/^\]/u);
    }

    if (take(/^\(/u)) {
      return collect(/^\)/u);
    }

    const path = take(/^(?:\w+::)*(\w+)!?/u) ?? fail("not a literal");
    const fields: Record<string, RustValue> = {};

    if (take(/^\(/u)) {
      collect(/^\)/u);
    } else if (take(/^\{/u)) {
      list(/^\}/u, () => {
        const field = take(/^(\w+):/u) ?? fail("expected a field");
        fields[field[1]] = value();
      });
    }

    return { args: items, fields, name: path[1] };
  };

  if (!declared) {
    throw new Error(`${file}: no table named ${name}`);
  }

  const table = value();

  if (!take(/^;/u)) {
    fail("the table goes on after its literal");
  }

  return Array.isArray(table) ? table : [table];
};

export type NativeMenuEntry =
  | { separator: true }
  | {
      children?: NativeMenuEntry[];
      /** An action Settings lists that has no menu item. */
      hidden?: boolean;
      id: string;
      keys: string[];
      /** Fills the title's `%d`. */
      ordinal?: number;
      /** Filled as the menu opens. */
      filled?: boolean;
      title: string;
    };

const strings = (value: RustValue | undefined) =>
  (Array.isArray(value) ? value : [value]).filter(
    (item): item is string => typeof item === "string"
  );

/** The menu bar of `crates/lilo-app/src/menus.rs`, the Spaces menu included. */
export const readMenus = (
  source: string,
  file = "crates/lilo-app/src/menus.rs"
): NativeMenuEntry[] => {
  const entries = (values: RustValue[]): NativeMenuEntry[] =>
    values.flatMap((entry): NativeMenuEntry[] => {
      if (typeof entry !== "object" || Array.isArray(entry)) {
        throw new TypeError(`${file}: a menu holds something that is no entry`);
      }

      const { args, name } = entry;
      const [first = "", second = "", third = "", fourth = ""] = args.map(
        (arg) => (typeof arg === "string" ? arg : "")
      );
      const inner = args.find((arg) => Array.isArray(arg)) ?? [];

      switch (name) {
        case "Line": {
          return [{ separator: true }];
        }
        case "Developer": {
          return entries(inner);
        }
        case "Item": {
          return [{ id: first, keys: strings(inner), title: second }];
        }
        case "Keys": {
          return [
            { hidden: true, id: first, keys: strings(inner), title: second },
          ];
        }
        case "Digits": {
          return Array.from({ length: 9 }, (_, index) => {
            const ordinal = index + 1;
            const last = ordinal === 9 && third !== "";

            return {
              id: `${first}${ordinal}`,
              keys: [`${fourth}${ordinal}`],
              ...(last ? {} : { ordinal }),
              title: last ? third : second,
            };
          });
        }
        case "Menu": {
          return [{ children: entries(inner), id: "", keys: [], title: first }];
        }
        case "Filled": {
          if (second !== "spaces") {
            return [{ filled: true, id: "", keys: [], title: first }];
          }

          const [before = [], after = []] = readTable(source, "SPACES", file);
          const digits = readTable(source, "SPACE_DIGITS", file);

          return [
            {
              children: entries([before, digits, after].flat()),
              id: "",
              keys: [],
              title: first,
            },
          ];
        }
        default: {
          throw new Error(`${file}: a menu entry of an unknown kind: ${name}`);
        }
      }
    });

  return entries(readTable(source, "BAR", file));
};

export interface NativeAction {
  category: string;
  defaults: string[];
  id: string;
  ordinal?: number;
  title: string;
}

/** What Settings lists under Shortcuts, in its order. */
export const readActions = (source: string, file?: string): NativeAction[] => {
  const walk = (
    category: string,
    entries: NativeMenuEntry[]
  ): NativeAction[] =>
    entries.flatMap((entry) => {
      if ("separator" in entry) {
        return [];
      }

      if (entry.children) {
        return walk(category || entry.title, entry.children);
      }

      const { id, keys, ordinal, title } = entry;

      return id
        ? [
            {
              category,
              defaults: keys,
              id,
              ...(ordinal ? { ordinal } : {}),
              title,
            },
          ]
        : [];
    });

  return walk("", readMenus(source, file));
};
