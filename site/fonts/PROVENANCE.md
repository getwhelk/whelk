# Where these faces came from, and how they are checked

Each face here is an **unmodified** copy of a file from its project's own
release. `xtask lint-notices` hashes each file and fails the push when a
file and its row disagree.

- Fraunces 1.000: `UnderCaseType_Fraunces_1.000.zip` from
  https://github.com/undercasetype/Fraunces/releases/tag/1.000
- Inter 4.1: `Inter-4.1.zip` from https://github.com/rsms/inter/releases/tag/v4.1

Fetched 2026-09-30. Both are under the SIL Open Font License 1.1, and neither
declares a Reserved Font Name.

| file | upstream | path in the release | SHA-256 |
| --- | --- | --- | --- |
| `Fraunces72pt-Light.woff2` | Fraunces 1.000 | `Fonts - Web/static/Fraunces72pt-Light.woff2` | `9077f66a8787adc2a7dd46ec101290cf983c83621b3e6ce522658187e14677ae` |
| `Fraunces72pt-Regular.woff2` | Fraunces 1.000 | `Fonts - Web/static/Fraunces72pt-Regular.woff2` | `031791370780f96b39ebc294d9db8c28a3db152ea129257b25e400a3ed01985a` |
| `Fraunces72pt-LightItalic.woff2` | Fraunces 1.000 | `Fonts - Web/static/Fraunces72pt-LightItalic.woff2` | `3d061176b419add8608fce0698d983fce4f1d8c1b6f3d4e70d56fd3bcd617a4f` |
| `Fraunces72pt-Italic.woff2` | Fraunces 1.000 | `Fonts - Web/static/Fraunces72pt-Italic.woff2` | `acc8c803cacf4987ef768739fa98750a2ee72b57e20561c82063c438778f1333` |
| `Inter-Regular.woff2` | Inter 4.1 | `web/Inter-Regular.woff2` | `e06f6b1bc553aaea4e4668023ed0ab0a147129c3107f511bc7d03d361b0ae085` |
| `Inter-Medium.woff2` | Inter 4.1 | `web/Inter-Medium.woff2` | `0ff3e94614e1493eb556314fd247ae6c4a85a7783b4cc86be539940cf83f2a48` |
| `Inter-SemiBold.woff2` | Inter 4.1 | `web/Inter-SemiBold.woff2` | `5cb7103e4e605989afebc03d989c79201e54b21b5183db33981f70db9178a301` |

Check them:

```sh
shasum -a 256 site/fonts/*.woff2
```

Do not re-cut a face to save bytes. A re-cut changes the bytes, the hash no
longer matches, and the push fails.
