# Third-party notices

Cotabby Rust is an independent AGPL v3 modification of [Cotabby for Windows](https://github.com/Msde-7/cotabby-windows/tree/ddce8239d564f312fb198f9f90bcd0116ee617f9), itself based on [Cotabby for macOS](https://github.com/FuJacob/cotabby). The original contributors retain their rights. See [LICENSE](LICENSE). The Rust rewrite, portable Windows packaging and English word variants were prepared on 2026-12-19.

- The tray icon and emoji search data come from the upstream Windows project. We converted popularity and synonym lists into text tables. The gemoji data carries [GitHub's MIT notice](assets/Gemoji-MIT.txt).
- [Rust dependency notices](assets/Rust-notices.txt) cover the locked Windows x64 dependency graph including build tools.
- The public candidate excludes model weights, inference DLLs and third-party speech runtimes. Their licenses and notices need separate review before any redistribution.

## SymSpell

The English dictionary comes from the upstream SymSpell assets. The Rust build filters to lowercase ASCII entries, adds selected US spelling variants and indexes log frequencies.

```
MIT License

Copyright (c) 2018 Wolf Garbe

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

Upstream: https://github.com/wolfgarbe/SymSpell

## Frequency dictionaries

`assets/frequency_dictionary_en_82_765.txt` is the English frequency
dictionary that ships with SymSpell. Per SymSpell, it is derived from two sources.

### Google Books Ngram data (CC BY 3.0)

The word frequencies are derived from the Google Books Ngram dataset, released under
the Creative Commons Attribution 3.0 Unported license (CC BY 3.0). The data is used
in derived form (word/frequency pairs).

- Dataset: https://books.google.com/ngrams
- License: https://creativecommons.org/licenses/by/3.0/

### SCOWL (Spell Checker Oriented Word Lists)

The word list is derived from SCOWL by Kevin Atkinson:

```
Copyright 2000-2026 by Kevin Atkinson

Permission to use, copy, modify, distribute, and sell any part of the English
Speller Database (ESDB, previously known as SCOWLv2), or word lists
created from it, is hereby granted without fee, provided that the above
copyright notice appears in all copies and that both the above copyright
notice and this notice appear in supporting documentation. Kevin Atkinson
makes no representations about the suitability of this database for any
purpose. It is provided "as is" without express or implied warranty.
```

SCOWL itself incorporates material from several sources (12dicts by Alan Beale,
ENABLE2K, the UK Advanced Cryptics Dictionary by J Ross Beresford, WordNet by
Princeton University, and others). Their individual copyright notices are in the
full SCOWL copyright file.

- Project: http://wordlist.aspell.net/
- Full copyright: https://github.com/en-wl/wordlist/blob/v2/Copyright
