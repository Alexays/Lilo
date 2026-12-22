# Why the interface is a web page

Lilo's sidebar, tab strip, command bar, panels and settings are a Svelte app ([`lilo-ui/`](../lilo-ui/)). Stitch draws it as one page over the whole window, with the tabs' pages in the slots it lays out ([ARCHITECTURE.md](ARCHITECTURE.md#a-window)). What needs the system stays native: the window frame and its material, the close, minimize and zoom buttons, the menus and the system's dialogs.

## What it buys

- **One compositor.** The interface and the pages share a window, an input path and a frame. A blur, a slide or a rounded corner over a page is CSS, and nothing has to agree on who gets a click.
- **No engine of its own.** The interface runs on the engine Lilo ships for pages, inside Lilo's process.
- **Speed of work.** Hot reload, the whole interface in any browser without building the app (`make ui-preview`), unit tests and Playwright specs against a fake host, and the same components in the website's demo.
- **One set of catalogs.** The interface and the native menus translate from the same JSON files ([I18N.md](I18N.md)).

## What it costs

- System conventions (fonts, spacing, focus rings, motion) are rebuilt in CSS and checked by eye against the system's.
- A bridge between the interface and the app, typed and checked at each end.
- The engine must be fast at rest and on small changes: the interface is the page that is always open. Nothing in it may run at idle.

## When a screen moves to native

- **A measured cost that traces to the web layer**, which a native version would remove. "Native is faster" is not enough without a number.
- **A system surface the web cannot draw:** a window material, window controls, menus. These are already native, and new ones go the same way.

Everything else stays in Svelte.
