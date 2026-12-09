# Font fixtures

Unmodified fonts under the SIL Open Font License 1.1, each beside its licence. Dekto's font
tests read them; hostile inputs are made by patching copies of these bytes inside a test,
never by shipping broken files.

| File                      | Kind                                | From                                                      | Licence                                          |
| ------------------------- | ----------------------------------- | --------------------------------------------------------- | ------------------------------------------------ |
| `FiraMono-Medium.ttf`     | TrueType, static, weight 500        | `cosmic-text` 0.19.0 crate, `fonts/`                      | [FiraMono-OFL.txt](FiraMono-OFL.txt)             |
| `Inter-Regular.ttf`       | TrueType, static, weight 400        | `cosmic-text` 0.19.0 crate, `fonts/`                      | [Inter-OFL.txt](Inter-OFL.txt)                   |
| `NotoSansHebrew.ttf`      | TrueType, variable (`fvar`, 2 axes) | `cosmic-text` 0.19.0 crate, `fonts/`                      | [NotoSansHebrew-OFL.txt](NotoSansHebrew-OFL.txt) |
| `EBGaramond12-Italic.otf` | CFF (`OTTO`), static, italic        | font-kit at rev `94b0f28`, `resources/tests/eb-garamond/` | [EBGaramond-OFL.txt](EBGaramond-OFL.txt)         |

`NotoSansHebrew-OFL.txt` is the OFL text the `cosmic-text` crate ships for its Noto fonts,
with the copyright line this font's own `name` table states (name ID 0). The other licence
files are copied as their source ships them.

SHA-256:

```
5f9173ce3d05fadef74c7eed06570d54e4f75bd0cd9860726fb2987a7f848292  FiraMono-Medium.ttf
3127f0b873387ee37e2040135a06e9e9c05030f509eb63689529becf28b50384  Inter-Regular.ttf
3d4fef85b449ade4d165de982969374fa30b2a5fe7bc679f5a3f5bfc047fb703  NotoSansHebrew.ttf
a9dcdaead6d59df1d784300b9360ced64ec2b98d6e2cb7d9a591513824332f39  EBGaramond12-Italic.otf
```
