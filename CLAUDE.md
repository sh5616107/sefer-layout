# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## מה זה

"כתר הספר": תוכנת Windows לעימוד ספרי קודש בעברית, ב-Tauri 2. מעל מנוע העימוד TypesetOK (Rust), עם ממשק ב-TypeScript נקי, בלי פריימוורק. רישיון TOK-NCCL 1.2 (`LICENSE.md`). המפרט שהקוד מפנה אליו ("spec 4.1" וכו') הוא `UI_SPEC_v2.md`, שאינו במאגר.

## פקודות

- הרצה: `npm install` ואז `npx tauri dev` (Vite על פורט 1420).
- בדיקת טיפוסים בממשק: `npx tsc --noEmit -p .`. אין בדיקות TS ואין linter.
- בדיקות המנוע: `cd engine && cargo test -p tok-typeset`. בדיקה אחת: `cargo test -p tok-typeset <שם_הבדיקה>`.
  - שלוש בדיקות ב-`hebrew_justify` ו-`test_multiple_parallel_footnote_apparatuses_layout` נכשלות מראש, לא בגלל שינוי שלך (בעקבות שינויי המנוע ב-`engine/ENGINE_PATCHES.md`).
- בדיקות הממשק ב-Rust: `cd src-tauri && cargo test --lib` (בדיקה אחת: `cargo test --lib <שם>`). בלינוקס:
  - צריך `apt-get install -y libgtk-3-dev libwebkit2gtk-4.1-dev`.
  - `src-tauri/src/files.rs` משתמש ב-`std::os::windows::fs::OpenOptionsExt` בנעילת הקובץ (`take_lock`). כדי לקמפל בלינוקס מוחקים זמנית את ה-`use` ואת `.share_mode/.attributes/.custom_flags`, מריצים, ומחזירים. את העקיפה לא מכניסים ל-commit.
- כלי אבחון: `src-tauri/examples` (`diag.rs` מדפיס אבחוני עימוד לקובץ `.tok`: `cargo run --example diag -- <path>`). הגופנים נקראים מ-`$APPDATA/local.typeset-ui.app/fonts.json`, ובלי הגופנים של המשתמש מספר העמודים לא יצא כמו אצלו.
- ספריית העיטורים: `npm run ornaments` בונה את `ornaments/` מתוך `scripts/ornaments/*.mjs` (העיטורים מצוירים כקוד). `npm run ornaments:publish` מפרסם (מעלים קודם `version` ב-`ornaments/pack.json`).
- פרסום גרסה: `npm run release -- "מה חדש"`. רץ רק ב-Windows עם מפתח חתימה, אחרי העלאת הגרסה בשלושה קבצים יחד (`package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`). לא מפרסמים ולא מציעים לפרסם אלא אם יוני ביקש במפורש.

## ארכיטקטורה

**המנוע** (`engine/`): עותק מקומי של TypesetOK 0.36.1 (crates: `tok-core` מודל ומסמך, `tok-typeset` עימוד ושבירת שורות, `tok-pdf`, `tok-storage` קובץ `.tok`). `src-tauri/Cargo.toml` מצביע על המאגר המקורי, אבל `[patch]` שם מחליף אותו בעותק המקומי, כך שכל שינוי ב-`engine/` נכנס לבנייה. כל שינוי במנוע מתועד ב-`engine/ENGINE_PATCHES.md` (בעברית: הבעיה, השינוי, הקבצים). בראש כל קובץ במנוע ששונה יש הודעת `NOTICE` (סעיף 4.5 ברישיון): כשמשנים קובץ מוסיפים את התאריך לשורה `Changed on`, וקובץ שמשתנה בפעם הראשונה מקבל הודעה חדשה. שדה חדש ב-`ParagraphStyle` צריך להיכנס גם למפתח המטמון ב-`layout_cache.rs`.

**השכבה ב-Rust** (`src-tauri/src`): המנוע מקושר כספרייה, בלי שרת. `lib.rs` מחזיק את `AppState` (ספר פתוח, נעילה, הגדרות, קטלוג גופנים) ורושם את כל הפקודות ב-`generate_handler!`. כל פקודה לממשק נמצאת ב-`cmds.rs`, וכל פקודה חדשה צריכה גם רישום שם.
- `book.rs`: הספר הפתוח (`DocumentRoot` של המנוע), ביטול ושחזור בתמונות מצב, והעימוד האחרון.
- `meta.rs`: כל מה שהממשק שומר מעבר למודל המנוע (חלקים, עיצוב, ויתורים) נמצא בתוך המסמך, תחת `metadata.document_settings["ui"]`, כך שהספר נשאר קובץ אחד.
- `layout.rs`: העימוד של המנוע ומה שהממשק מוסיף מעליו (חלקים מוסתרים, שער ותוכן עניינים שנוצרים, מספור לפי חלק, כותרות עליונות, אבחונים). העימוד רץ ב-thread נפרד (`cmds.rs`) ומודיע לממשק באירועים `layout-start` / `layout-done`.
- `svg.rs`: מצייר עמוד מעומד כ-SVG מקווי הגליפים עצמם, כך שהמסך זהה ל-PDF. הקואורדינטות לפי `tok-pdf`.
- `design.rs` (תבניות ועיצוב), `docx.rs` (ייבוא Word), `notebox.rs` (תמונה וטבלה בתוך הערת שוליים), `export.rs` (PDF ובדיקת דפוס), `proof.rs` (הגהה), `files.rs` (שמירה אטומית, נעילה, הגדרות), `fonts.rs` (גופני Windows), `pagetpl.rs` (עמודי הקדשה ועילוי נשמת מטופס), `divider.rs` (עמודי חוצץ), `library.rs` / `libpack.rs` (ספריית עיטורים של המשתמש ושל התוכנה, שמורדת מהשחרורים הציבוריים), `bookindex.rs` (מפתח עניינים ומפתח מקורות שנבנים בעימוד), `sources.rs` (זיהוי מראי מקומות, ובדיקתם מול אוצריא דרך שרת מקומי על `127.0.0.1:36917`).

**התוסף לאוצריא** (`plugins/otzaria-sources`): HTML ו-JS בלי בנייה. מושך מכתר הספר את רשימת המקורות, מאתר אותם באוצריא ומחזיר את הטקסט. ההסבר ב-README שבתיקייה.

**הממשק** (`src/*.ts`): `api.ts` מגדיר את הטיפוסים שתואמים למבני Rust, ו-`call(cmd, args)` עוטף את `invoke`. `state.ts` מחזיק מצב גלובלי `S` ואוטובוס אירועים (`emit` / `on`). `main.ts` מחבר הכול. כל ה-CSS ב-`src/styles.css`, עם משתני צבע ב-`:root`.

אפשר להריץ את הממשק בדפדפן בלי Rust (למשל לצילומי מסך) אם מזריקים `window.__TAURI_INTERNALS__` מדומה לפני `main.ts` ומריצים `npm run dev`.

## מוסכמות

- הערות בקוד באנגלית. הודעות commit, README ו-`ENGINE_PATCHES.md` בעברית.
- כל טקסט הסבר בממשק שארוך ממשפט אחד נכנס לבועת הסבר (?), לא כטקסט גלוי בפאנל.
- שפת העיצוב: גווני נייר חמים, הדגשה בנחושת (`#8a5a2b`), אדום רק לשגיאות, העמוד תמיד לבן, בלי צללים.
- שבירת שורה בתוך פסקה היא U+2028 (`tok_typeset::engine::LINE_BREAK`). בכותרת או ברשימה מנקים אותה עם `layout::one_line`.
