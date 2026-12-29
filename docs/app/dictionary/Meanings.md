# Offline word meanings

The JMdict data is copyright © Electronic Dictionary Research and Development Group. KotoBar uses a modified English subset from JMdict dated 2026-12-07 via [jmdict-simplified](https://github.com/scriptin/jmdict-simplified/releases/tag/3.6.2%2B20261208010459). The derived dictionary in src/meanings.bin and embedded copies in the executable and WebAssembly module are licensed under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). See the [EDRDG dictionary licence](https://www.edrdg.org/edrdg/licence.html).

KotoBar selects short English glosses, removes some qualifiers, maps dictionary forms and readings to UniDic token IDs, and adds grammar labels and common word overrides. The group does not endorse these modifications. To reconstruct the table, extract the English JSON archive and run `node browser/meanings.cjs path/to/jmdict-eng-3.6.2.json` from the KotoBarRust folder before rebuilding both Rust targets.
