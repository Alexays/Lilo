import type { ImageMetadata } from "astro";
import { getImage } from "astro:assets";

import blueprint from "../../../crates/lilo-app/resources/AppIcons/blueprint.png";
import clay from "../../../crates/lilo-app/resources/AppIcons/clay.png";
import frost from "../../../crates/lilo-app/resources/AppIcons/frost.png";
import graphite from "../../../crates/lilo-app/resources/AppIcons/graphite.png";
import neon from "../../../crates/lilo-app/resources/AppIcons/neon.png";
import night from "../../../crates/lilo-app/resources/AppIcons/night.png";
import pixel from "../../../crates/lilo-app/resources/AppIcons/pixel.png";
import pride from "../../../crates/lilo-app/resources/AppIcons/pride.png";
import riso from "../../../crates/lilo-app/resources/AppIcons/riso.png";
import spring from "../../../crates/lilo-app/resources/AppIcons/spring.png";
import bitwarden from "../../../lilo-ui/public/password-managers/nngceckbapebfimnlniiiahkandclblb.png?inline";
import alexays from "../assets/demo/alexays.jpg";
import board from "../assets/demo/board.svg?url";
import browser from "../assets/demo/browser.svg?url";
import codex from "../assets/demo/codex.png?inline";
import github from "../assets/demo/github.svg?url";
import classic from "../assets/demo/lilo-classic.png";
import music from "../assets/demo/music.svg?url";
import notes from "../assets/demo/notes.svg?url";
import travel from "../assets/demo/travel.svg?url";
import darkReader from "../assets/extensions/dark-reader.png?inline";
import type { DemoAssets } from "../demo/assets";

const optimize = async (src: ImageMetadata, width: number) => {
  const image = await getImage({ format: "webp", quality: 90, src, width });

  return image.src;
};

export const getDemoAssets = async (): Promise<DemoAssets> => ({
  appIcons: await Promise.all(
    (
      [
        ["classic", classic],
        ["night", night],
        ["frost", frost],
        ["blueprint", blueprint],
        ["riso", riso],
        ["pixel", pixel],
        ["neon", neon],
        ["graphite", graphite],
        ["spring", spring],
        ["pride", pride],
        ["clay", clay],
      ] as const
    ).map(async ([id, src]) => ({
      dataURL: await optimize(src, 128),
      id,
    }))
  ),
  images: {
    alexays: await optimize(alexays, 64),
    bitwarden,
    board,
    browser,
    codex,
    darkReader,
    github,
    lilo: "/favicon.svg",
    music,
    notes,
    travel,
  },
});
