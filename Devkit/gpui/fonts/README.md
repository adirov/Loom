# Fonts of the Linux client

IBM Plex Sans 3.005, unmodified, from the official release [`@ibm/plex-sans@1.1.0`](https://github.com/IBM/plex/releases/tag/%40ibm%2Fplex-sans%401.1.0) (`ibm-plex-sans.zip`, folder `fonts/complete/ttf`). The licence is the SIL Open Font License in [license.txt](license.txt). Only the Linux build includes them; macOS and Windows use their system fonts for letters.

`medium` text has a face of its own. IBM Plex Sans Variable would be smaller, but it has no Cyrillic and no Greek.

SHA-256:

```
a9c6ef9942c49e49d11e11a6dacc0b3a087978757e9b22a06b8ac22a6400fb15  IBMPlexSans-Italic.ttf
331c8639d7598b2cde62a911a71db195e30cb655cd6bdf2e324a7e984955f907  IBMPlexSans-Medium.ttf
975dcda37d80f038dcd143c22e33ca2d97a0cc5a929aace1c749153b0fe1afa5  IBMPlexSans-Regular.ttf
a20caf8286023a6a7a85e40b1d2a4ae9fc3e3b1f9eda8f4c542dd4986af67bb1  IBMPlexSans-SemiBold.ttf
147106b619423a82b40f6d64bace074ad5b786e59f48023bda69d63b1755fb82  IBMPlexSans-SemiBoldItalic.ttf
91c25c350d3cac39da2736d74f7ba37ef648f5237a4e330a240615bc8d8c4360  license.txt
```

# Country flags and new emoji of the Windows client

The emoji font of Windows has no country flags: it shows 🇩🇪 as the letters "DE". `LoomFlags.ttf` holds only the 259 flags of Noto Color Emoji. The emoji font of Windows 10 also ends at Unicode 12 and shows newer emoji such as 🫶 as empty boxes. `LoomEmoji.ttf` holds only the 236 emoji of Noto Color Emoji that are made of characters since Unicode 13, and the five skin tones. New sequences that contain an older character, such as wrestlers with skin tones, are left out.

Both are flat color layers (`COLR` version 0) that DirectWrite draws. Only text with a pair of country letters asks for the flags, and only text with an emoji that the font of this Windows lacks asks for the emoji. Country letters that make no flag, as in 🇪🇳, are empty in `LoomFlags.ttf`, so the host draws them as 🄴🄽. Only the Windows build includes them. The licence of both is the SIL Open Font License in [flags-license.txt](flags-license.txt).

[emoji.py](emoji.py) makes them from [`2D/fonts/Noto-COLRv1.ttf`](https://github.com/googlefonts/noto-emoji/blob/v2026-09-24-unicode18_0/2D/fonts/Noto-COLRv1.ttf) of the release v2026-09-24-unicode18_0 and [`emoji-test.txt`](https://www.unicode.org/Public/18.0.0/emoji/emoji-test.txt) of Unicode 18 with fontTools 4.69.1: `python emoji.py Noto-COLRv1.ttf emoji-test.txt LoomFlags.ttf LoomEmoji.ttf`. It leaves out soft shading and shapes under 16 of 1,024 units.

SHA-256:

```
b8e25ea68db82f9e4d0aee921f4420be2be39887bd5c893a2ad98710531f9d0c  Noto-COLRv1.ttf
8f3735cda1f92a779d78af67cf86066bb1f07143dc22f2ac29394d9bc57ab21a  emoji-test.txt
145bda48f2d9344240026fec631423685a54ee1cd8ae9cd570641f0e53d85b7d  LoomFlags.ttf
870abeedb6468479451f095e2e5cda264792596fc3c022f1ab97a26f88e18cd9  LoomEmoji.ttf
```
