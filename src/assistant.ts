// Animated cartoon studio assistant ("Voxie" / Воксі): roams, runs, explains setup in 4 languages, and speaks aloud.
import voxieIdle from "./assets/voxie-idle.png";
import voxieRun from "./assets/voxie-run.png";
import voxieTalk from "./assets/voxie-talk.png";
import voxieCheer from "./assets/voxie-cheer.png";
import { on } from "./api";
import { esc, icon } from "./ui";
import { S, listen, saveSettings } from "./store";

type Lang = "uk" | "en" | "ru" | "it";
type Pose = "idle" | "walk" | "run" | "talk" | "cheer";
type Topic = "context" | "startup" | "gpu" | "rollback" | "style" | "hotkeys";

interface CopyPack {
  name: string;
  badge: string;
  dock: string;
  minimize: string;
  close: string;
  voiceOn: string;
  voiceOff: string;
  back: string;
  next: string;
  done: string;
  tourBtn: string;
  readyStt: string;
  needStt: string;
  readyMic: string;
  needMic: string;
  hasProj: string;
  needProj: string;
  topics: { id: Topic; label: string }[];
  tour: { title: string; text: string; go?: string; goLabel?: string }[];
  views: Record<string, { title: string; text: string }>;
  faq: Record<Exclude<Topic, "context">, { title: string; text: string; go?: string; goLabel?: string }>;
}

const COPY: Record<Lang, CopyPack> = {
  uk: {
    name: "Воксі",
    badge: "Гід",
    dock: "Покликати Воксі",
    minimize: "Згорнути помічника",
    close: "Закрити підказку",
    voiceOn: "Озвучення увімкнено",
    voiceOff: "Озвучити голосом",
    back: "Назад",
    next: "Далі",
    done: "Почати роботу!",
    tourBtn: "Повторити тур",
    readyStt: "Розпізнавання готове",
    needStt: "Потрібна модель або ключ",
    readyMic: "Мікрофон підключено",
    needMic: "Перевір мікрофон",
    hasProj: "Проєкт відкрито",
    needProj: "Створи проєкт",
    topics: [
      { id: "startup", label: "Що треба для запуску?" },
      { id: "gpu", label: "GPU і моделі" },
      { id: "rollback", label: "Чому відкат?" },
      { id: "style", label: "Стиль з аудіо" },
      { id: "hotkeys", label: "Гарячі клавіші" },
    ],
    tour: [
      {
        title: "Привіт! Я Воксі — твій студійний гід",
        text: "Я допоможу налаштувати VoxTake за хвилину. Програма веде текст як караоке, стежить за темпом і інтонацією, сама відкочує невдалу фразу без зупинки запису та збирає чистий final.wav + субтитри.",
      },
      {
        title: "Крок 1: Розпізнавання (Whisper або Хмара)",
        text: "Зайди в «Розпізнавання». Якщо маєш відеокарту NVIDIA — натисни «Налаштувати відеокарту» і постав модель Large v3 Turbo. На процесорі найкраще підійде Whisper Small, або ж додай ключ хмарного провайдера.",
        go: "models",
        goLabel: "Відкрити Розпізнавання",
      },
      {
        title: "Крок 2: Мікрофон і тест кімнати",
        text: "У «Налаштуваннях» обери свій мікрофон і натисни «Перевірити кімнату (3 с)» — я підкажу, чи не шумить фон і чи немає перевантаження. Там же можна ввімкнути зворотний відлік перед стартом.",
        go: "settings",
        goLabel: "Відкрити Налаштування",
      },
      {
        title: "Крок 3: Встав текст або імпортуй файл",
        text: "У розділі «Текст» встав сценарій або завантаж .txt / .md / .srt / .vtt. Обери один із 31 стилів (або створи свій з будь-якого референс-аудіо), перевір розбивку на фрази та тисни «Створити проєкт».",
        go: "script",
        goLabel: "Перейти до Тексту",
      },
      {
        title: "Крок 4: Запис, суфлер і фінал",
        text: "На Сцені тисни Пробіл (або глобальну Ctrl+Alt+R) і просто читай. Можеш винести плаваючий «Суфлер» поверх інших вікон, редагувати фрази на місці, порівнювати дублі у вікні «Дублі» й зібрати готовий final.wav!",
        go: "stage",
        goLabel: "На Сцену",
      },
    ],
    views: {
      stage: {
        title: "Сцена — пульт диктора",
        text: "Тисни Пробіл для старту. Червона риска під словами показує темп стилю. Якщо фраза не вдалась — лунає «тік» і суфлер поверне на її початок. Олівцем угорі можна поправити текст фрази, а біля шкали є кнопка «До незаписаної».",
      },
      script: {
        title: "Підготовка сценарію",
        text: "Встав текст або імпортуй .txt/.srt. Натисни «Розбити на фрази»: Enter всередині фрази ділить її на дві, а Backspace на початку — з'єднує з попередньою.",
      },
      projects: {
        title: "Твої проєкти",
        text: "Тут видно прогрес фраз, стиль, середній бал і статус final.wav. Можна шукати проєкти, перейменовувати прямо на картці або відкривати папку з дублями.",
      },
      styles: {
        title: "Стилі зачитки",
        text: "Налаштовуй темп, паузи, діапазон інтонації та гучність повзунками, прив'язуй референс-аудіо або створюй новий стиль із будь-якого MP3/WAV. Також працює імпорт та експорт стилів у JSON.",
      },
      models: {
        title: "Моделі та прискорення",
        text: "Для української й мультимовних текстів на NVIDIA найкраща Large v3 Turbo. На CPU обирай Small або Small (q5). Хмарні провайдери можна поєднати з локальною моделлю для миттєвої підсвітки слів.",
      },
      settings: {
        title: "Налаштування студії",
        text: "Перевір тишу в кімнаті за 3 секунди, налаштуй моніторинг у навушниках, відлік перед стартом, масштаб/дзеркало суфлера, фільтр 80 Гц, LUFS (YouTube -14 / Подкаст -16) та експорт субтитрів .srt.",
      },
    },
    faq: {
      startup: {
        title: "Що потрібно для першого запису?",
        text: "Лише три речі: 1) встановлена модель Whisper (або хмарний ключ), 2) обраний мікрофон, 3) створений проєкт із текстом і стилем. Дивись статусні бейджі вище — зелені означають готовність!",
        go: "models",
        goLabel: "Перевірити моделі",
      },
      gpu: {
        title: "Як прискорити розпізнавання на GPU?",
        text: "На Windows з відеокартою NVIDIA натисни «Налаштувати відеокарту» у вкладці «Розпізнавання» — VoxTake сам завантажить CUDA-бібліотеки. На Mac Metal працює одразу з коробки.",
        go: "models",
        goLabel: "У Розпізнавання",
      },
      rollback: {
        title: "Чому спрацьовує автовідкат?",
        text: "Якщо пропущено слово, темп сильно відхилився від стилю, інтонація монотонна чи була довга пауза/запинка — дубль іде в кошик, а суфлер повертає фразу. Усі пороги гнучко регулюються в Налаштуваннях.",
        go: "settings",
        goLabel: "Правила відкату",
      },
      style: {
        title: "Як скопіювати стиль з аудіо?",
        text: "Перейди у «Стилі», введи назву в блоці «Стиль з аудіо» та обери запис диктора (MP3, WAV, FLAC, M4A). Програма зніме темп, паузи, висоту голосу, тембр і збереже фрази для кнопки «Референс».",
        go: "styles",
        goLabel: "Відкрити Стилі",
      },
      hotkeys: {
        title: "Швидкі клавіші без миші",
        text: "На Сцені: Пробіл — старт/стоп, P — пауза, Backspace — відкат, ←/→ — навігація, Enter — позначити дубль хорошим, ? — повна шпаргалка. Глобальні Ctrl+Alt+… працюють навіть у треї!",
      },
    },
  },
  en: {
    name: "Voxie",
    badge: "Guide",
    dock: "Summon Voxie",
    minimize: "Minimize assistant",
    close: "Close tip",
    voiceOn: "Voice enabled",
    voiceOff: "Speak tips aloud",
    back: "Back",
    next: "Next",
    done: "Start recording!",
    tourBtn: "Replay tour",
    readyStt: "Speech engine ready",
    needStt: "Model or key needed",
    readyMic: "Mic connected",
    needMic: "Check microphone",
    hasProj: "Project open",
    needProj: "Create project",
    topics: [
      { id: "startup", label: "Setup checklist" },
      { id: "gpu", label: "GPU & models" },
      { id: "rollback", label: "Why auto-rollback?" },
      { id: "style", label: "Style from audio" },
      { id: "hotkeys", label: "Shortcuts" },
    ],
    tour: [
      {
        title: "Hey! I'm Voxie — your studio assistant",
        text: "I'll help you get VoxTake running in a minute. It highlights words as you speak, tracks your pace & pitch against a style, rolls back bad phrases automatically without stopping, and builds final.wav + SRT.",
      },
      {
        title: "Step 1: Speech Recognition (Whisper or Cloud)",
        text: "Open 'Recognition'. With an NVIDIA GPU, click 'Set up GPU' and install Large v3 Turbo. On CPU, Whisper Small is the sweet spot — or add a Cloud API key.",
        go: "models",
        goLabel: "Open Recognition",
      },
      {
        title: "Step 2: Microphone & Room Check",
        text: "In 'Settings', pick your microphone and run the 3-second 'Check room' test to measure background noise and clipping. You can also set a pre-roll countdown before recording starts.",
        go: "settings",
        goLabel: "Open Settings",
      },
      {
        title: "Step 3: Paste Script or Import File",
        text: "In 'Script', paste text or import .txt / .md / .srt / .vtt. Pick one of 31 styles (or extract one from reference audio), fine-tune phrase splits, and click 'Create project'.",
        go: "script",
        goLabel: "Go to Script",
      },
      {
        title: "Step 4: Record, Prompter & Export",
        text: "On Stage press Space (or global Ctrl+Alt+R) and read naturally. Pop out the floating Prompter, tweak phrases inline, compare takes in 'All takes', and export final.wav + final.srt!",
        go: "stage",
        goLabel: "Go to Stage",
      },
    ],
    views: {
      stage: {
        title: "Stage — Voiceover Deck",
        text: "Press Space to record. The crimson runner shows target style pace. Bad takes tick softly and rewind without stopping. Edit any phrase with the pencil icon or jump straight to uncovered lines.",
      },
      script: {
        title: "Script Preparation",
        text: "Paste your text or import .txt/.srt subtitles. Click 'Split into phrases': press Enter inside a phrase to split it, or Backspace at the start to merge with the previous one.",
      },
      projects: {
        title: "Your Projects",
        text: "Track phrase completion, style, average score, and export status. Search projects, rename inline on any card, or open the folder on disk.",
      },
      styles: {
        title: "Reading Styles",
        text: "Adjust tempo, pauses, pitch range, and loudness with sliders, attach reference audio samples, extract a style from any MP3/WAV, or import/export styles as JSON.",
      },
      models: {
        title: "Models & Acceleration",
        text: "On NVIDIA GPUs, Large v3 Turbo gives top accuracy fast. On CPU, start with Whisper Small. You can also pair local live highlighting with a Cloud STT engine for final verdicts.",
      },
      settings: {
        title: "Studio Settings",
        text: "Test room noise in 3 seconds, configure headphone monitoring, pre-roll countdown, prompter scale/mirror mode, 80 Hz high-pass filter, LUFS target, and .srt subtitle export.",
      },
    },
    faq: {
      startup: {
        title: "What do I need before recording?",
        text: "Just three things: 1) a loaded Whisper model or cloud key, 2) an active microphone, 3) a project with your script and style. Green badges above mean you're ready!",
        go: "models",
        goLabel: "Check models",
      },
      gpu: {
        title: "How to enable GPU acceleration?",
        text: "On Windows with NVIDIA, click 'Set up GPU' in Recognition — VoxTake downloads the CUDA runtime automatically. On macOS, Metal acceleration works out of the box.",
        go: "models",
        goLabel: "Open Recognition",
      },
      rollback: {
        title: "Why did VoxTake roll back?",
        text: "A phrase rewinds if words are missed, pace drifts outside tolerance, pitch is too flat, or there's a filler/long pause. Every rule and threshold is customizable in Settings.",
        go: "settings",
        goLabel: "Rollback rules",
      },
      style: {
        title: "How to clone a style from audio?",
        text: "In 'Styles', enter a name in 'Style from audio' and pick a clean recording (MP3/WAV/FLAC/M4A). VoxTake extracts tempo, pauses, pitch, timbre, and phrase samples.",
        go: "styles",
        goLabel: "Open Styles",
      },
      hotkeys: {
        title: "Hands-free shortcuts",
        text: "On Stage: Space = rec/stop, P = pause, Backspace = rollback, ←/→ = prev/next, Enter = mark good, ? = cheat-sheet. Global Ctrl+Alt+… shortcuts work even when minimized!",
      },
    },
  },
  ru: {
    name: "Вокси",
    badge: "Гид",
    dock: "Позвать Вокси",
    minimize: "Свернуть помощника",
    close: "Закрыть подсказку",
    voiceOn: "Озвучка включена",
    voiceOff: "Озвучить голосом",
    back: "Назад",
    next: "Далее",
    done: "Начать запись!",
    tourBtn: "Повторить тур",
    readyStt: "Распознавание готово",
    needStt: "Нужна модель или ключ",
    readyMic: "Микрофон подключён",
    needMic: "Проверь микрофон",
    hasProj: "Проект открыт",
    needProj: "Создай проект",
    topics: [
      { id: "startup", label: "Что нужно для старта?" },
      { id: "gpu", label: "GPU и модели" },
      { id: "rollback", label: "Почему откат?" },
      { id: "style", label: "Стиль из аудио" },
      { id: "hotkeys", label: "Горячие клавиши" },
    ],
    tour: [
      {
        title: "Привет! Я Вокси — твой студийный гид",
        text: "Помогу настроить VoxTake за минуту. Программа ведёт текст как караоке, проверяет темп и интонацию, сама откатывает неудачную фразу без остановки записи и собирает готовый final.wav + субтитры.",
      },
      {
        title: "Шаг 1: Распознавание речи",
        text: "Открой «Розпізнавання». На видеокарте NVIDIA нажми «Налаштувати відеокарту» и скачай Large v3 Turbo. На процессоре лучше подойдёт Whisper Small, либо укажи ключ облачного провайдера.",
        go: "models",
        goLabel: "Открыть модели",
      },
      {
        title: "Шаг 2: Микрофон и тест комнаты",
        text: "В настройках выбери микрофон и запусти 3-секундную проверку шума комнаты. Здесь же можно включить обратный отсчёт перед началом записи.",
        go: "settings",
        goLabel: "Открыть настройки",
      },
      {
        title: "Шаг 3: Текст и стиль",
        text: "Вставь текст или импортируй .txt / .md / .srt / .vtt. Выбери стиль из 31 готового (или сними профиль из референс-аудио) и создай проект.",
        go: "script",
        goLabel: "Перейти к тексту",
      },
      {
        title: "Шаг 4: Запись и финал",
        text: "На Сцене жми Пробел (или глобальную Ctrl+Alt+R). Используй плавающий суфлёр, редактируй фразы на месте, отбирай дубли и собирай final.wav + final.srt!",
        go: "stage",
        goLabel: "На Сцену",
      },
    ],
    views: {
      stage: {
        title: "Сцена — пульт диктора",
        text: "Жми Пробел для старта. Красная метка ведёт темп стиля. При ошибке прозвучит тихий «тик» и фраза вернётся на начало без остановки записи.",
      },
      script: {
        title: "Подготовка текста",
        text: "Вставь сценарий или импортируй субтитры .srt/.vtt. Enter в списке фраз делит строку, Backspace в начале склеивает с предыдущей.",
      },
      projects: {
        title: "Проекты",
        text: "Здесь отображаются прогресс, стиль, средний балл и статус final.wav. Проекты можно искать и переименовывать прямо в карточке.",
      },
      styles: {
        title: "Стили озвучки",
        text: "Настраивай темп, паузы, интонацию и громкость ползунками, извлекай стиль из MP3/WAV или обменивайся профилями через JSON.",
      },
      models: {
        title: "Модели и GPU",
        text: "На NVIDIA GPU модель Large v3 Turbo работает быстро и максимально точно. На CPU выбирай Small или Small (q5).",
      },
      settings: {
        title: "Настройки студии",
        text: "Проверь шум комнаты, включи мониторинг в наушниках, отсчёт старта, зеркало суфлёра, фильтр 80 Гц, целевой LUFS и экспорт .srt.",
      },
    },
    faq: {
      startup: {
        title: "Что нужно для записи?",
        text: "Три шага: 1) загруженная модель Whisper или ключ облака, 2) активный микрофон, 3) созданный проект. Зелёные статусы сверху показывают готовность.",
        go: "models",
        goLabel: "Проверить модели",
      },
      gpu: {
        title: "Как включить ускорение на GPU?",
        text: "На Windows с NVIDIA нажми «Налаштувати відеокарту» — библиотеки CUDA скачаются автоматически. На Mac Metal встроен изначально.",
        go: "models",
        goLabel: "В Распознавание",
      },
      rollback: {
        title: "Почему срабатывает откат?",
        text: "Фраза откатывается при пропуске слов, уходе темпа от стиля, монотонной интонации или длинной паузе. Пороги гибко настраиваются.",
        go: "settings",
        goLabel: "Настроить правила",
      },
      style: {
        title: "Как создать стиль из аудио?",
        text: "В разделе «Стилі» укажи название и выбери чистую запись диктора (MP3/WAV/FLAC). Программа сама измерит темп, паузы, высоту голоса и тембр.",
        go: "styles",
        goLabel: "Открыть Стили",
      },
      hotkeys: {
        title: "Управление с клавиатуры",
        text: "На Сцене: Пробел — старт/стоп, P — пауза, Backspace — откат, ←/→ — фразы, Enter — хороший дубль, ? — шпаргалка клавиш.",
      },
    },
  },
  it: {
    name: "Voxie",
    badge: "Guida",
    dock: "Chiama Voxie",
    minimize: "Riduci assistente",
    close: "Chiudi suggerimento",
    voiceOn: "Voce attiva",
    voiceOff: "Leggi ad alta voce",
    back: "Indietro",
    next: "Avanti",
    done: "Inizia a registrare!",
    tourBtn: "Ripeti tour",
    readyStt: "Motore vocale pronto",
    needStt: "Serve modello o chiave",
    readyMic: "Microfono connesso",
    needMic: "Controlla microfono",
    hasProj: "Progetto aperto",
    needProj: "Crea progetto",
    topics: [
      { id: "startup", label: "Cosa serve per iniziare?" },
      { id: "gpu", label: "GPU e modelli" },
      { id: "rollback", label: "Perché il riavvolgimento?" },
      { id: "style", label: "Stile da audio" },
      { id: "hotkeys", label: "Scorciatoie" },
    ],
    tour: [
      {
        title: "Ciao! Sono Voxie — la tua guida da studio",
        text: "Ti aiuto a configurare VoxTake in un attimo. Evidenzia le parole in diretta, verifica ritmo e intonazione, riavvolge le frasi errate senza fermare la registrazione e crea final.wav + SRT.",
      },
      {
        title: "Passo 1: Riconoscimento vocale",
        text: "Apri la sezione modelli. Con una GPU NVIDIA attiva CUDA e installa Large v3 Turbo. Su CPU scegli Whisper Small oppure aggiungi una chiave Cloud.",
        go: "models",
        goLabel: "Apri Riconoscimento",
      },
      {
        title: "Passo 2: Microfono e test stanza",
        text: "Nelle impostazioni scegli il microfono ed esegui il test di 3 secondi sul rumore ambientale. Puoi anche impostare il conto alla rovescia prima del via.",
        go: "settings",
        goLabel: "Apri Impostazioni",
      },
      {
        title: "Passo 3: Testo e stile",
        text: "Incolla il testo o importa .txt / .md / .srt / .vtt. Scegli uno dei 31 stili (o estrailo da un audio di riferimento) e crea il progetto.",
        go: "script",
        goLabel: "Vai al Testo",
      },
      {
        title: "Passo 4: Registra, Gobbo e Finale",
        text: "Sul Palco premi Spazio (o Ctrl+Alt+R ovunque) e leggi. Usa il gobbo flottante, modifica le frasi al volo ed esporta final.wav + final.srt!",
        go: "stage",
        goLabel: "Vai al Palco",
      },
    ],
    views: {
      stage: {
        title: "Palco di registrazione",
        text: "Premi Spazio per iniziare. L'indicatore rosso segue il ritmo dello stile. In caso di errore, un lieve tic ti riporta all'inizio della frase senza interrompere la sessione.",
      },
      script: {
        title: "Preparazione testo",
        text: "Incolla il copione o importa sottotitoli .srt/.vtt. Premi Invio in una frase per dividerla o Backspace all'inizio per unirla alla precedente.",
      },
      projects: {
        title: "I tuoi progetti",
        text: "Controlla l'avanzamento delle frasi, lo stile, il punteggio medio e lo stato di final.wav. Puoi cercare o rinominare i progetti direttamente dalla scheda.",
      },
      styles: {
        title: "Stili di lettura",
        text: "Regola ritmo, pause, intonazione e volume con gli slider, estrai uno stile da qualsiasi MP3/WAV o importa/esporta profili in JSON.",
      },
      models: {
        title: "Modelli e GPU",
        text: "Su GPU NVIDIA Large v3 Turbo offre velocità e precisione elevate. Su CPU usa Whisper Small.",
      },
      settings: {
        title: "Impostazioni studio",
        text: "Misura il rumore della stanza in 3 secondi, regola il monitoraggio in cuffia, il conto alla rovescia, la modalità specchio del gobbo, filtro 80 Hz, LUFS ed export .srt.",
      },
    },
    faq: {
      startup: {
        title: "Cosa serve per registrare?",
        text: "Solo tre cose: 1) modello Whisper o chiave Cloud, 2) microfono collegato, 3) un progetto creato. I badge verdi qui sopra confermano che è tutto pronto!",
        go: "models",
        goLabel: "Controlla modelli",
      },
      gpu: {
        title: "Come accelerare con la GPU?",
        text: "Su Windows con NVIDIA clicca il pulsante di configurazione GPU nella scheda modelli: le librerie CUDA vengono scaricate automaticamente. Su Mac Metal è già integrato.",
        go: "models",
        goLabel: "Apri modelli",
      },
      rollback: {
        title: "Perché la frase è tornata indietro?",
        text: "Succede se salti una parola, vai troppo veloce/lento, l'intonazione è piatta o c'è una pausa lunga. Ogni regola si personalizza nelle impostazioni.",
        go: "settings",
        goLabel: "Regole",
      },
      style: {
        title: "Come clonare uno stile da un audio?",
        text: "Nella scheda Stili inserisci un nome e seleziona una registrazione pulita (MP3/WAV/FLAC): VoxTake analizza ritmo, pause, intonazione e timbro.",
        go: "styles",
        goLabel: "Apri Stili",
      },
      hotkeys: {
        title: "Scorciatoie da tastiera",
        text: "Sul Palco: Spazio = avvia/ferma, P = pausa, Backspace = ripeti frase, ←/→ = sposta, Invio = segna buono, ? = guida rapida.",
      },
    },
  },
};

const POSE_SRC: Record<Pose, string> = {
  idle: voxieIdle,
  walk: voxieRun,
  run: voxieRun,
  talk: voxieTalk,
  cheer: voxieCheer,
};

const TTS_LOCALE: Record<Lang, string> = { uk: "uk-UA", en: "en-US", ru: "ru-RU", it: "it-IT" };

function resolveLang(): Lang {
  const raw = (S.settings?.assistant?.lang || S.settings?.language || "uk").toLowerCase();
  if (raw.startsWith("en")) return "en";
  if (raw.startsWith("ru")) return "ru";
  if (raw.startsWith("it")) return "it";
  return "uk";
}

export function initAssistant(nav: (view: string) => void, getView: () => string) {
  const layer = document.createElement("div");
  layer.id = "voxie-layer";
  layer.innerHTML = `
    <div id="voxie-actor" class="is-idle" role="button" tabindex="0" aria-label="Воксі — помічник">
      <div class="voxie-fx" id="voxie-fx"></div>
      <div class="voxie-shadow" id="voxie-shadow"></div>
      <div class="voxie-body" id="voxie-body"><img id="voxie-img" src="${voxieIdle}" alt="Voxie" draggable="false" /></div>
    </div>
    <div id="voxie-bubble" hidden></div>
    <button id="voxie-dock" hidden><img src="${voxieIdle}" alt="" /><span id="voxie-dock-label"></span></button>
  `;
  document.body.appendChild(layer);

  const actor = document.getElementById("voxie-actor")!;
  const body = document.getElementById("voxie-body")!;
  const shadow = document.getElementById("voxie-shadow")!;
  const fx = document.getElementById("voxie-fx")!;
  const img = document.getElementById("voxie-img") as HTMLImageElement;
  const bubble = document.getElementById("voxie-bubble")!;
  const dock = document.getElementById("voxie-dock")!;
  const dockLabel = document.getElementById("voxie-dock-label")!;

  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
  let pose: Pose = "idle";
  let x = Math.max(260, window.innerWidth - 150);
  let targetX = x;
  let dir = -1; // 1 = right, -1 = left
  let phase = 0;
  let idleWait = 2.8;
  let cheerUntil = 0;
  let lastPuff = 0;
  let hovered = false;
  let bubbleOpen = false;
  let tourActive = false;
  let tourStep = 0;
  let topic: Topic = "context";
  let clickTimer: number | null = null;
  let rafId = 0;
  let lastTs = performance.now();

  const bounds = () => {
    const min = 240;
    const max = Math.max(min + 40, window.innerWidth - 116);
    return [min, max] as const;
  };

  function setPose(next: Pose) {
    if (pose === next) return;
    pose = next;
    img.src = POSE_SRC[next];
    actor.classList.toggle("is-idle", next === "idle");
    actor.classList.toggle("is-talk", next === "talk");
    actor.classList.toggle("is-cheer", next === "cheer");
  }

  function spawnFx(kind: "puff" | "note") {
    if (reduced || document.hidden) return;
    const el = document.createElement("span");
    if (kind === "puff") {
      el.className = "voxie-puff";
      el.style.left = dir > 0 ? "18px" : "64px";
    } else {
      el.className = "voxie-note";
      el.textContent = ["♪", "♫", "✦"][Math.floor(Math.random() * 3)];
      el.style.left = `${22 + Math.random() * 44}px`;
      el.style.top = `${-6 + Math.random() * 14}px`;
    }
    fx.appendChild(el);
    setTimeout(() => el.remove(), kind === "puff" ? 560 : 1100);
  }

  function speak(text: string) {
    if (!S.settings?.assistant?.voice || typeof speechSynthesis === "undefined") return;
    speechSynthesis.cancel();
    const lang = resolveLang();
    const u = new SpeechSynthesisUtterance(text);
    const code = TTS_LOCALE[lang].slice(0, 2);
    const voices = speechSynthesis.getVoices();
    const match = voices.find((v) => v.lang.toLowerCase().startsWith(code));
    if (match) {
      u.voice = match;
      u.lang = match.lang;
    } else {
      u.lang = TTS_LOCALE[lang];
    }
    u.rate = 1.03;
    speechSynthesis.speak(u);
  }

  function stopSpeak() {
    if (typeof speechSynthesis !== "undefined") speechSynthesis.cancel();
  }

  function clearSpotlight() {
    document.querySelectorAll(".voxie-spotlight").forEach((el) => el.classList.remove("voxie-spotlight"));
  }

  function updateSpotlight(goView?: string) {
    clearSpotlight();
    if (bubbleOpen && goView) {
      document.querySelector(`.rail-btn[data-view="${goView}"]`)?.classList.add("voxie-spotlight");
    }
  }

  function positionBubble() {
    if (bubble.hidden) return;
    const baseBottom = getView() === "stage" ? 78 : 18;
    const bw = Math.min(360, window.innerWidth - 260);
    const left = Math.max(232, Math.min(x + 46 - bw * 0.6, window.innerWidth - bw - 16));
    bubble.style.left = `${Math.round(left)}px`;
    bubble.style.bottom = `${baseBottom + 106}px`;
  }

  function renderBubble() {
    if (!bubbleOpen) {
      bubble.hidden = true;
      clearSpotlight();
      return;
    }
    const lang = resolveLang();
    const c = COPY[lang];
    const sttOk = !!S.state?.ready;
    const micOk = !!S.state?.device;
    const projOk = !!S.project;
    let title = "";
    let text = "";
    let go: string | undefined;
    let goLabel: string | undefined;

    if (tourActive) {
      const step = c.tour[tourStep] ?? c.tour[0];
      title = step.title;
      text = step.text;
      go = step.go;
      goLabel = step.goLabel;
    } else if (topic === "context") {
      const v = c.views[getView()] ?? c.views.stage;
      title = v.title;
      text = v.text;
    } else {
      const f = c.faq[topic];
      title = f.title;
      text = f.text;
      go = f.go;
      goLabel = f.goLabel;
    }

    updateSpotlight(tourActive ? go : undefined);

    const statusHtml = `
      <div class="vx-status">
        <span class="tag ${sttOk ? "good" : "accent"}">${esc(sttOk ? c.readyStt : c.needStt)}</span>
        <span class="tag ${micOk ? "good" : "accent"}">${esc(micOk ? c.readyMic : c.needMic)}</span>
        <span class="tag ${projOk ? "good" : ""}">${esc(projOk ? c.hasProj : c.needProj)}</span>
      </div>`;

    const chipsHtml = !tourActive
      ? `<div class="vx-chips">${c.topics
          .map((t) => `<button class="vx-chip" data-topic="${t.id}">${esc(t.label)}</button>`)
          .join("")}<button class="vx-chip" data-tour-again>${esc(c.tourBtn)}</button></div>`
      : "";

    const footHtml = tourActive
      ? `<div class="vx-foot">
          <span class="vx-step">${tourStep + 1} / ${c.tour.length}</span>
          ${go ? `<button class="btn btn-sm" data-go="${go}">${esc(goLabel ?? "")}</button>` : ""}
          ${tourStep > 0 ? `<button class="btn btn-sm btn-ghost" data-prev>${esc(c.back)}</button>` : ""}
          <button class="btn btn-sm btn-solid" data-next>${esc(tourStep + 1 < c.tour.length ? c.next : c.done)}</button>
        </div>`
      : go
        ? `<div class="vx-foot"><span class="vx-step"></span><button class="btn btn-sm btn-solid" data-go="${go}">${esc(goLabel ?? "")}</button></div>`
        : "";

    const voiceOn = !!S.settings?.assistant?.voice;
    bubble.innerHTML = `
      <div class="vx-head">
        <span class="vx-name">${esc(c.name)} <span class="vx-badge">${esc(c.badge)}</span></span>
        <div class="vx-langs" role="group" aria-label="Language">
          ${(["uk", "en", "ru", "it"] as Lang[])
            .map((l) => `<button data-lang="${l}" class="${l === lang ? "is-active" : ""}">${l.toUpperCase()}</button>`)
            .join("")}
        </div>
        <button class="btn btn-ghost btn-icon vx-btn-sm" data-voice title="${esc(voiceOn ? c.voiceOn : c.voiceOff)}" aria-label="${esc(voiceOn ? c.voiceOn : c.voiceOff)}">${icon(voiceOn ? "volume-2" : "volume-x")}</button>
        <button class="btn btn-ghost btn-icon vx-btn-sm" data-min title="${esc(c.minimize)}" aria-label="${esc(c.minimize)}">${icon("chevron-down")}</button>
        <button class="btn btn-ghost btn-icon vx-btn-sm" data-close title="${esc(c.close)}" aria-label="${esc(c.close)}">${icon("x")}</button>
      </div>
      <div class="vx-title">${esc(title)}</div>
      <div class="vx-text">${esc(text)}</div>
      ${statusHtml}
      ${chipsHtml}
      ${footHtml}
    `;
    bubble.hidden = false;
    positionBubble();

    // Wire bubble buttons
    bubble.querySelectorAll<HTMLElement>("[data-lang]").forEach((b) =>
      b.addEventListener("click", async () => {
        const nextLang = b.dataset.lang as Lang;
        await saveSettings({ assistant: { ...S.settings.assistant, lang: nextLang } }).catch(() => {});
        renderBubble();
      }),
    );
    bubble.querySelector("[data-voice]")!.addEventListener("click", async () => {
      const next = !S.settings.assistant.voice;
      await saveSettings({ assistant: { ...S.settings.assistant, voice: next } }).catch(() => {});
      if (!next) stopSpeak();
      else speak(`${title}. ${text}`);
      renderBubble();
    });
    bubble.querySelector("[data-min]")!.addEventListener("click", async () => {
      bubbleOpen = false;
      stopSpeak();
      renderBubble();
      await saveSettings({ assistant: { ...S.settings.assistant, minimized: true } }).catch(() => {});
      syncVisibility();
    });
    bubble.querySelector("[data-close]")!.addEventListener("click", async () => {
      bubbleOpen = false;
      stopSpeak();
      if (tourActive && !S.settings.assistant.onboarding_done) {
        tourActive = false;
        await saveSettings({ assistant: { ...S.settings.assistant, onboarding_done: true } }).catch(() => {});
      }
      renderBubble();
    });
    bubble.querySelectorAll<HTMLElement>("[data-topic]").forEach((b) =>
      b.addEventListener("click", () => {
        topic = b.dataset.topic as Topic;
        renderBubble();
      }),
    );
    bubble.querySelector("[data-tour-again]")?.addEventListener("click", () => {
      tourActive = true;
      tourStep = 0;
      renderBubble();
    });
    bubble.querySelector("[data-go]")?.addEventListener("click", (e) => {
      const v = (e.currentTarget as HTMLElement).dataset.go!;
      nav(v);
      positionBubble();
    });
    bubble.querySelector("[data-prev]")?.addEventListener("click", () => {
      tourStep = Math.max(0, tourStep - 1);
      renderBubble();
    });
    bubble.querySelector("[data-next]")?.addEventListener("click", async () => {
      if (tourStep + 1 < c.tour.length) {
        tourStep += 1;
        renderBubble();
      } else {
        tourActive = false;
        bubbleOpen = false;
        stopSpeak();
        await saveSettings({ assistant: { ...S.settings.assistant, onboarding_done: true } }).catch(() => {});
        renderBubble();
        triggerCheer();
      }
    });

    if (S.settings?.assistant?.voice) speak(`${title}. ${text}`);
  }

  function triggerCheer() {
    cheerUntil = performance.now() + 1700;
    setPose("cheer");
    spawnFx("note");
    setTimeout(() => spawnFx("note"), 260);
    setTimeout(() => spawnFx("note"), 560);
  }

  function syncVisibility() {
    const a = S.settings?.assistant ?? { enabled: true, minimized: false, onboarding_done: false, voice: false, lang: "" };
    const quiet = S.state?.mode === "recording";
    layer.hidden = !a.enabled;
    layer.classList.toggle("is-quiet", quiet);
    if (!a.enabled) {
      bubbleOpen = false;
      stopSpeak();
      renderBubble();
      return;
    }
    if (quiet) {
      if (bubbleOpen) {
        bubbleOpen = false;
        stopSpeak();
        renderBubble();
      }
      actor.hidden = false;
      dock.hidden = true;
      return;
    }
    dockLabel.textContent = COPY[resolveLang()].dock;
    actor.hidden = !!a.minimized;
    dock.hidden = !a.minimized;
    if (a.minimized && bubbleOpen) {
      bubbleOpen = false;
      stopSpeak();
      renderBubble();
    }
  }

  function loop(now: number) {
    const dt = Math.min(0.05, (now - lastTs) / 1000);
    lastTs = now;
    const baseBottom = getView() === "stage" ? 78 : 18;
    const [minX, maxX] = bounds();
    x = Math.max(minX, Math.min(maxX, x));
    targetX = Math.max(minX, Math.min(maxX, targetX));

    const quiet = S.state?.mode === "recording";
    const active = S.settings?.assistant?.enabled && !S.settings?.assistant?.minimized && !document.hidden;
    let bounceY = 0;
    let tiltDeg = 0;
    let shadowScale = 1;

    if (active) {
      if (quiet) {
        targetX = maxX;
        const dx = targetX - x;
        if (Math.abs(dx) > 4) {
          dir = dx > 0 ? 1 : -1;
          x += dir * Math.min(Math.abs(dx), 220 * dt);
          setPose("run");
        } else {
          dir = -1;
          setPose("idle");
        }
      } else if (now < cheerUntil) {
        setPose("cheer");
        dir = x < window.innerWidth * 0.5 ? 1 : -1;
      } else if (bubbleOpen) {
        dir = x < window.innerWidth * 0.5 ? 1 : -1;
        setPose("talk");
      } else if (hovered || reduced) {
        setPose("idle");
      } else {
        const dx = targetX - x;
        const absDx = Math.abs(dx);
        if (absDx > 6) {
          dir = dx > 0 ? 1 : -1;
          const fast = absDx > 240;
          const speed = fast ? 225 : 92;
          x += dir * Math.min(absDx, speed * dt);
          phase += dt * (fast ? 16 : 9.5);
          const hop = Math.abs(Math.sin(phase));
          bounceY = hop * (fast ? 11 : 6.5);
          tiltDeg = dir * (fast ? 10 : 4.5);
          shadowScale = 1 - hop * 0.28;
          setPose(fast ? "run" : "walk");
          if (fast && now - lastPuff > 110) {
            lastPuff = now;
            spawnFx("puff");
          }
        } else {
          setPose("idle");
          idleWait -= dt;
          if (idleWait <= 0) {
            idleWait = 3.5 + Math.random() * 4.5;
            targetX = minX + Math.random() * (maxX - minX);
          }
        }
      }

      actor.style.transform = `translate3d(${Math.round(x)}px, ${-baseBottom}px, 0)`;
      body.style.transform = `translateY(${-bounceY.toFixed(1)}px) scaleX(${dir}) rotate(${(dir * tiltDeg).toFixed(1)}deg)`;
      shadow.style.transform = `scaleX(${shadowScale.toFixed(2)})`;
      if (bubbleOpen) positionBubble();
    }

    rafId = requestAnimationFrame(loop);
  }

  actor.addEventListener("mouseenter", () => { hovered = true; });
  actor.addEventListener("mouseleave", () => { hovered = false; });
  actor.addEventListener("click", () => {
    if (clickTimer != null) return;
    clickTimer = window.setTimeout(() => {
      clickTimer = null;
      bubbleOpen = !bubbleOpen;
      if (bubbleOpen) {
        topic = "context";
        renderBubble();
      } else {
        stopSpeak();
        renderBubble();
      }
    }, 200);
  });
  actor.addEventListener("dblclick", (e) => {
    e.preventDefault();
    if (clickTimer != null) {
      clearTimeout(clickTimer);
      clickTimer = null;
    }
    actor.classList.remove("is-spin");
    void actor.offsetWidth;
    actor.classList.add("is-spin");
    setTimeout(() => actor.classList.remove("is-spin"), 620);
    triggerCheer();
  });
  actor.addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      actor.click();
    }
  });

  dock.addEventListener("click", async () => {
    await saveSettings({ assistant: { ...S.settings.assistant, minimized: false } }).catch(() => {});
    syncVisibility();
    bubbleOpen = true;
    topic = "context";
    renderBubble();
  });

  window.addEventListener("resize", () => {
    const [minX, maxX] = bounds();
    x = Math.max(minX, Math.min(maxX, x));
    targetX = Math.max(minX, Math.min(maxX, targetX));
    positionBubble();
  });

  window.addEventListener("voxie:tour", () => {
    tourActive = true;
    tourStep = 0;
    bubbleOpen = true;
    syncVisibility();
    targetX = Math.max(260, window.innerWidth - 180);
    renderBubble();
  });

  listen("settings", () => {
    syncVisibility();
    if (bubbleOpen) renderBubble();
  });
  listen("state", () => {
    syncVisibility();
    if (bubbleOpen) renderBubble();
  });
  listen("project", () => {
    if (bubbleOpen) renderBubble();
  });
  on("complete", () => {
    if (S.settings?.assistant?.enabled && !S.settings?.assistant?.minimized) triggerCheer();
  });

  // Start first-run guided tour automatically if not yet completed
  syncVisibility();
  if (S.settings?.assistant?.enabled && !S.settings?.assistant?.minimized && !S.settings?.assistant?.onboarding_done) {
    tourActive = true;
    tourStep = 0;
    setTimeout(() => {
      if (S.state?.mode !== "recording" && S.settings?.assistant?.enabled && !S.settings?.assistant?.minimized) {
        bubbleOpen = true;
        renderBubble();
      }
    }, 650);
  }
  rafId = requestAnimationFrame(loop);

  return {
    onViewChange() {
      positionBubble();
      if (bubbleOpen && !tourActive && topic === "context") renderBubble();
    },
    destroy() {
      cancelAnimationFrame(rafId);
      stopSpeak();
      layer.remove();
    },
  };
}
