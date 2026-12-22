# Energy

Nothing in Lilo runs at rest: a page nobody sees stops after a while, a hidden window receives no update, and no feature polls. This page says how to measure it.

## What Lilo does with background tabs

- Past a number of hidden pages (12 by default, 24 or 4 with the other presets of **Settings > Tabs and Spaces > Idle tabs**), the one unseen for longest goes to sleep: its history is saved, and it loads again when you show it.
- Pages that play sound, capture, load or hold an edited field never sleep, nor does a tab marked **Never Sleep**.
- A terminal without output runs nothing.

## Measuring

`make energy-sample` samples the running Lilo once a second and writes the average and peak CPU, the idle wakeups and the energy impact of each kind of process (the app, its pages, media, GPU, terminal shells, git):

```bash
make energy-sample LABEL=before DURATION=120
# run the other build on the same tabs, then:
make energy-sample LABEL=after DURATION=120
make energy-compare            # BEFORE=before AFTER=after
```

Compare builds on the same Mac, with the same tabs, the window in front and the Mac left alone, over several alternating runs, and keep the medians. [DEBUGGING.md](DEBUGGING.md#7-measuring-energy) describes the options.
