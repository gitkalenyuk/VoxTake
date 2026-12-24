# Сайт VoxTake

[Відкрити сайт](https://gitkalenyuk.github.io/VoxTake/) · [Спробувати суфлер](https://gitkalenyuk.github.io/VoxTake/#styles) · [Випуски](https://github.com/gitkalenyuk/VoxTake/releases)

Шаблон `index.html`, стилі й сценарій перетворюються на статичні файли в `dist-pages/`. Вміст цієї папки призначений для шляху `/VoxTake/`. Для складання потрібен Node.js 22 або новіший. Усі команди нижче виконуються з кореня репозиторію.

## Перегляд і тести

```sh
npm ci
npm run site:build
npx playwright install chromium webkit firefox --only-shell
npm run site:test
```

Без даних випуску показуються очікувані адреси GitHub Releases без розмірів файлів. Для ручного перегляду виконайте команду нижче й відкрийте адресу, яку вона виведе. Для зупинки натисніть Ctrl+C.

```sh
node --input-type=module -e "import {serve} from './website/tests/server.mjs'; console.log((await serve()).url)"
```

Тести Node.js перевіряють метадані й контрольні суми, а Playwright перевіряє інтерфейс у Chromium, WebKit та Firefox. Сервер для тестів слухає лише `127.0.0.1`. Демо використовує ті самі стилі, що й застосунок, та оцінює час підсвічування слів за темпом і паузами. Натисніть слово або скористайтеся стрілками в тексті, щоб змінити позицію. Клавіша пробілу запускає й зупиняє репетицію. Темп можна змінювати від 0,6× до 1,6×.

Браузер не записує звук, не зберігає введений сценарій у сховищі й не надсилає його на сервер. Шрифти, знімки та піктограми завантажуються із сайту.

## Оновлення ілюстрацій

Для швидкого завантаження головної ілюстрації використовується WebP, створений з [оригіналу студії](../src/assets/microphone-lilac.png). Якщо PNG змінився, оновіть його вебверсію перед складанням сайту.

```sh
ffmpeg -i src/assets/microphone-lilac.png -an -map_metadata -1 -c:v libwebp -quality 91 -compression_level 6 -frames:v 1 website/assets/microphone.webp
```

Для оновлення знімків і картки сайту виконайте такі команди.

```sh
node scripts/site-screens.mjs
npm run site:build
node scripts/preview-card.mjs
npm run site:build
npm run site:test
```

Перша команда запускатиме локальний вебперегляд студії на порту 1447 і перезапише п’ять PNG у `website/assets/screens/`. Скрипт використовує вигаданий проєкт «Ранковий трамвай». Скрипт `preview-card.mjs` готує картку 1200 × 630 для поширення посилання. Перед комітом перевірте знімки.

## Публікація

[Deploy GitHub Pages](../.github/workflows/pages.yml) читає номер версії з `package.json`, отримує метадані публічного випуску й файл `SHA256SUMS.txt`. Перед завантаженням на Pages перевіряються стани файлів, прямі адреси, розміри та збіг чотирьох контрольних сум із GitHub. Чернетка, попередня версія, неповний комплект або помилки тестів зупиняють публікацію. Попередній сайт залишається доступним.

Для відтворення цієї перевірки в Bash за наявності GitHub CLI виконайте такі команди.

```sh
tag="v$(node -p "require('./package.json').version")"
out=$(mktemp -d)
gh release view "$tag" --json assets,tagName,isDraft,isPrerelease > "$out/release.json"
gh release download "$tag" --pattern SHA256SUMS.txt --output "$out/SHA256SUMS.txt"
node scripts/build-pages.mjs "$out/release.json" "$out/SHA256SUMS.txt"
npm run site:test
```

Сайт публікується після змін його файлів у `main`, події публікації випуску або ручного запуску в Actions. Для випусків, створених через `GITHUB_TOKEN`, GitHub [обмежує запуск наступних процесів](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow), тому [Release Build](../.github/workflows/build.yml) прямо викликає процес Pages після публікації. Після розгортання перевіряється збіг SHA-256 отриманої сторінки з перевіреним HTML. За потреби окремо запустіть `gh workflow run pages.yml --ref main`.

[Скрипт складання](../scripts/build-pages.mjs) дозволяє лише перелічені відкриті ресурси. Вихідний код тестів, локальні записи та файли з `release/` до сайту не потрапляють.
