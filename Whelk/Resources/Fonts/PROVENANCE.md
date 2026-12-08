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
| `Fraunces72pt-Light.ttf` | Fraunces 1.000 | `Fonts - Desktop/static/ttf/Fraunces72pt-Light.ttf` | `81ddf78900db1bd34d526e6fbecc118d98b120d01902ea240eb83cee63829a05` |
| `Fraunces72pt-Regular.ttf` | Fraunces 1.000 | `Fonts - Desktop/static/ttf/Fraunces72pt-Regular.ttf` | `205391bc26f0b6aded3155ffacf62066ba11b16caee484792aee7384e9955141` |
| `Inter-Regular.ttf` | Inter 4.1 | `extras/ttf/Inter-Regular.ttf` | `40d692fce188e4471e2b3cba937be967878f631ad3ebbbdcd587687c7ebe0c82` |
| `Inter-Medium.ttf` | Inter 4.1 | `extras/ttf/Inter-Medium.ttf` | `97ad806f526e41546d46365bb3a393145f75b7b1568913db74549ad8b8dba872` |
| `Inter-SemiBold.ttf` | Inter 4.1 | `extras/ttf/Inter-SemiBold.ttf` | `78a843fade9d4612a5567302fb595b56976eb5fcebf4fea5a5912d638bafcde3` |
| `Inter-Bold.ttf` | Inter 4.1 | `extras/ttf/Inter-Bold.ttf` | `288316099b1e0a47a4716d159098005eef7c0066921f34e3200393dbdb01947f` |

Check them:

```sh
shasum -a 256 Whelk/Resources/Fonts/*.ttf
```
