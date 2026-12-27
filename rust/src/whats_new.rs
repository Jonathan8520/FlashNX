//! Réglages > Quoi de neuf: what each version changed, written for
//! the player in the nine languages of the interface. Short on purpose: a
//! title and a sentence or two per change, only what a player sees. The whole
//! story stays in CHANGELOG.md, in English.
//!
//! At each release, its block goes on top of `RELEASES` (version, date, the
//! notes in the nine languages). A block for a version newer than the app
//! running it shows as "Prochaine version": that is how a dev build reads the
//! notes of the release it prepares.
//!
//! The first time the app runs a version, the Réglages tab and its Quoi de
//! neuf section carry a gold dot until the notes are opened (`unseen`,
//! `mark_seen`).

use std::sync::Mutex;

/// Where the version whose notes were last opened is kept.
const SEEN_FILE: &str = "sdmc:/switch/FlashNX/whatsnew.seen";

/// What kind of change a note is: its icon and its word in the box.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Added,
    Changed,
    Fixed,
    Faster,
}

/// One change, in the order of the interface's languages: EN, FR, ES, RU,
/// DE, IT, PT, ZH, TR.
pub(crate) struct Note {
    pub kind: Kind,
    titles: [&'static str; 9],
    texts: [&'static str; 9],
}

impl Note {
    pub(crate) fn title(&self) -> &'static str {
        self.titles[lang()]
    }
    pub(crate) fn text(&self) -> &'static str {
        self.texts[lang()]
    }
}

pub(crate) struct Release {
    pub version: &'static str,
    /// "2026-11-19", or "" while it is not out.
    pub date: &'static str,
    pub notes: &'static [Note],
}

impl Release {
    /// A version newer than this app: the release being prepared.
    pub(crate) fn is_next(&self) -> bool {
        numbers(self.version) > numbers(crate::bugreport::APP_VERSION)
    }
}

fn numbers(v: &str) -> (u32, u32, u32) {
    let mut it = v.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

fn lang() -> usize {
    use crate::loc::Lang;
    match crate::loc::current() {
        Lang::En => 0,
        Lang::Fr => 1,
        Lang::Es => 2,
        Lang::Ru => 3,
        Lang::De => 4,
        Lang::It => 5,
        Lang::Pt => 6,
        Lang::Zh => 7,
        Lang::Tr => 8,
    }
}

/// Every version with notes, the newest first.
pub(crate) fn releases() -> &'static [Release] {
    RELEASES
}

static RELEASES: &[Release] = &[
    Release {
        version: "2.1.4",
        date: "2026-12-27",
        notes: &[
            Note {
                kind: Kind::Added,
                titles: [
                    "FlashNX's keyboard when the console's would freeze",
                    "Le clavier de FlashNX quand celui de la console planterait",
                    "El teclado de FlashNX cuando el de la consola la bloquearía",
                    "Клавиатура FlashNX, когда консольная подвесила бы консоль",
                    "Die FlashNX-Tastatur, wenn die der Konsole einfrieren würde",
                    "La tastiera di FlashNX quando quella della console la bloccherebbe",
                    "O teclado do FlashNX quando o do console travaria",
                    "主机键盘可能死机时改用 FlashNX 键盘",
                    "Konsolun klavyesi donduracaksa FlashNX klavyesi",
                ],
                texts: [
                    "With many modules running in the background, the console's keyboard could freeze the whole console. FlashNX then shows its own keyboard instead, and says why. Otherwise, the console's keyboard opens as before.",
                    "Avec beaucoup de modules en fond, le clavier de la console pouvait figer toute la console. FlashNX affiche alors son propre clavier, et dit pourquoi. Sinon, le clavier de la console s'ouvre comme avant.",
                    "Con muchos módulos en segundo plano, el teclado de la consola podía bloquear toda la consola. FlashNX muestra entonces su propio teclado y explica por qué. Si no, el teclado de la consola se abre como antes.",
                    "Когда в фоне работает много модулей, клавиатура консоли могла подвесить всю консоль. В этом случае FlashNX показывает свою клавиатуру и объясняет почему. В остальных случаях клавиатура консоли открывается как раньше.",
                    "Mit vielen Modulen im Hintergrund konnte die Tastatur der Konsole die ganze Konsole einfrieren. FlashNX zeigt dann seine eigene Tastatur und sagt, warum. Sonst öffnet sich die Tastatur der Konsole wie bisher.",
                    "Con molti moduli in background, la tastiera della console poteva bloccare tutta la console. FlashNX mostra allora la propria tastiera e spiega perché. Altrimenti la tastiera della console si apre come prima.",
                    "Com muitos módulos em segundo plano, o teclado do console podia travar o console inteiro. Nesse caso, o FlashNX mostra o próprio teclado e diz por quê. Fora isso, o teclado do console abre como antes.",
                    "后台运行的模块较多时，打开主机键盘可能让整台主机死机。这种情况下 FlashNX 会显示自己的键盘，并说明原因。其他情况下仍照常打开主机键盘。",
                    "Arka planda çok sayıda modül çalışırken konsolun klavyesi tüm konsolu dondurabiliyordu. FlashNX bu durumda kendi klavyesini gösteriyor ve nedenini söylüyor. Diğer durumlarda konsolun klavyesi eskisi gibi açılıyor.",
                ],
            },
            Note {
                kind: Kind::Added,
                titles: [
                    "Your shared profiles in Settings > Profile",
                    "Tes profils partagés dans Réglages > Profil",
                    "Tus perfiles compartidos en Ajustes > Perfil",
                    "Твои профили в разделе Настройки > Профиль",
                    "Deine geteilten Profile unter Einstellungen > Profil",
                    "I tuoi profili condivisi in Impostazioni > Profilo",
                    "Seus perfis compartilhados em Ajustes > Perfil",
                    "设置 > 个人资料 中查看你分享的配置",
                    "Ayarlar > Profil'de paylaştığın profiller",
                ],
                texts: [
                    "\"Shared by you\" lists the control profiles you shared, with the number of times players applied each one. A new block gives the figures of the whole community.",
                    "«\u{a0}Partagés par toi\u{a0}» liste les profils de touches que tu as partagés, avec le nombre de fois où chacun a été appliqué. Un nouveau bloc donne les chiffres de toute la communauté.",
                    "«Compartidos por ti» muestra los perfiles de controles que compartiste, con el número de veces que se aplicó cada uno. Un bloque nuevo da las cifras de toda la comunidad.",
                    "«Опубликованы тобой» показывает профили управления, которыми ты поделился, и сколько раз каждый из них применили. Новый блок показывает цифры всего сообщества.",
                    "„Von dir geteilt“ listet die Steuerungsprofile, die du geteilt hast, mit der Zahl, wie oft jedes angewendet wurde. Ein neuer Block zeigt die Zahlen der ganzen Community.",
                    "«Condivisi da te» elenca i profili dei comandi che hai condiviso, con il numero di volte in cui ciascuno è stato applicato. Un nuovo blocco mostra i numeri di tutta la community.",
                    "\"Compartilhados por você\" lista os perfis de controles que você compartilhou, com o número de vezes que cada um foi aplicado. Um novo bloco mostra os números de toda a comunidade.",
                    "“你分享的”会列出你分享过的按键配置，以及每个配置被应用的次数。新增的区块显示整个社区的数据。",
                    "\"Senin paylaştıkların\", paylaştığın kontrol profillerini ve her birinin kaç kez uygulandığını listeler. Yeni bir bölüm tüm topluluğun rakamlarını gösteriyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Games carry on after the HOME Menu or sleep",
                    "Les jeux reprennent après le menu HOME ou la veille",
                    "Los juegos siguen tras el menú HOME o el modo reposo",
                    "Игры продолжаются после меню HOME и спящего режима",
                    "Spiele laufen nach HOME-Menü oder Standby weiter",
                    "I giochi riprendono dopo il menu HOME o lo stand-by",
                    "Os jogos continuam depois do menu HOME ou do modo de espera",
                    "从 HOME 菜单或睡眠返回后游戏继续运行",
                    "Oyunlar HOME menüsü veya uykudan sonra devam ediyor",
                ],
                texts: [
                    "A game left for the HOME Menu or sleep during a long computation, such as a load, could be cut off or finish more slowly. It now carries on where it was, at full speed, and a game's clock no longer goes back after a long load.",
                    "Un jeu quitté pour le menu HOME ou la veille pendant un long calcul, un chargement par exemple, pouvait être coupé ou finir moins vite. Il reprend maintenant là où il en était, à pleine vitesse, et l'horloge d'un jeu ne recule plus après un long chargement.",
                    "Un juego que se dejaba por el menú HOME o el modo reposo durante un cálculo largo, como una carga, podía cortarse o terminar más despacio. Ahora sigue donde estaba, a toda velocidad, y el reloj de un juego ya no retrocede tras una carga larga.",
                    "Игру, оставленную ради меню HOME или спящего режима посреди долгого расчёта, например загрузки, могло прервать, или она заканчивала его медленнее. Теперь она продолжает с того же места на полной скорости, а часы игры больше не отматываются назад после долгой загрузки.",
                    "Ein Spiel, das mitten in einer langen Berechnung (etwa beim Laden) fürs HOME-Menü oder den Standby verlassen wurde, konnte abbrechen oder langsamer fertig werden. Jetzt läuft es mit voller Geschwindigkeit weiter, und seine Uhr geht nach langem Laden nicht mehr zurück.",
                    "Un gioco lasciato per il menu HOME o lo stand-by durante un calcolo lungo, come un caricamento, poteva interrompersi o finire più lentamente. Ora riprende da dove era, a piena velocità, e l'orologio di un gioco non torna più indietro dopo un caricamento lungo.",
                    "Um jogo deixado para o menu HOME ou o modo de espera durante um cálculo longo, como um carregamento, podia ser interrompido ou terminar mais devagar. Agora ele continua de onde estava, na velocidade máxima, e o relógio do jogo não volta mais depois de um carregamento longo.",
                    "游戏在长时间计算（例如加载）时切到 HOME 菜单或进入睡眠，可能会被中断，或之后变慢。现在它会以全速从原处继续，长时间加载后游戏的时钟也不再倒退。",
                    "Uzun bir hesaplama sırasında, örneğin yüklemede, HOME menüsü veya uyku için bırakılan bir oyun kesilebiliyor ya da daha yavaş bitiyordu. Artık tam hızla kaldığı yerden devam ediyor ve oyunun saati uzun bir yüklemeden sonra geri gitmiyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Extreme Pamplona starts from Flashpoint",
                    "Extreme Pamplona se lance depuis Flashpoint",
                    "Extreme Pamplona arranca desde Flashpoint",
                    "Extreme Pamplona запускается из Flashpoint",
                    "Extreme Pamplona startet aus Flashpoint",
                    "Extreme Pamplona parte da Flashpoint",
                    "Extreme Pamplona abre pelo Flashpoint",
                    "Extreme Pamplona 可从 Flashpoint 启动",
                    "Extreme Pamplona Flashpoint'ten açılıyor",
                ],
                texts: [
                    "The game stayed on its loading bar: Flashpoint's copy lacks one of its files. When a file is missing from Flashpoint, FlashNX now fetches it from the Wayback Machine.",
                    "Le jeu restait sur sa barre de chargement\u{a0}: il manque un de ses fichiers à la copie de Flashpoint. Quand un fichier manque chez Flashpoint, FlashNX va maintenant le chercher sur la Wayback Machine.",
                    "El juego se quedaba en su barra de carga: a la copia de Flashpoint le falta uno de sus archivos. Cuando falta un archivo en Flashpoint, FlashNX lo busca ahora en la Wayback Machine.",
                    "Игра застревала на полосе загрузки: в копии Flashpoint нет одного из её файлов. Если во Flashpoint не хватает файла, FlashNX теперь берёт его из Wayback Machine.",
                    "Das Spiel blieb beim Ladebalken stehen: Der Kopie von Flashpoint fehlt eine seiner Dateien. Fehlt bei Flashpoint eine Datei, holt FlashNX sie jetzt von der Wayback Machine.",
                    "Il gioco restava sulla barra di caricamento: alla copia di Flashpoint manca uno dei suoi file. Quando manca un file su Flashpoint, ora FlashNX lo prende dalla Wayback Machine.",
                    "O jogo ficava parado na barra de carregamento: falta um dos arquivos dele na cópia do Flashpoint. Quando falta um arquivo no Flashpoint, o FlashNX agora o busca na Wayback Machine.",
                    "游戏一直停在加载条：Flashpoint 的版本缺少它的一个文件。现在 Flashpoint 缺少文件时，FlashNX 会从 Wayback Machine 获取。",
                    "Oyun yükleme çubuğunda kalıyordu: Flashpoint'teki kopyasında dosyalarından biri eksik. Flashpoint'te bir dosya eksik olduğunda FlashNX artık onu Wayback Machine'den alıyor.",
                ],
            },
        ],
    },
    Release {
        version: "2.1.3",
        date: "2026-12-15",
        notes: &[
            Note {
                kind: Kind::Added,
                titles: [
                    "HOME Menu icon from Settings",
                    "L'icône du menu HOME dans les Réglages",
                    "El icono del menú HOME en Ajustes",
                    "Значок в меню HOME в настройках",
                    "Das HOME-Menü-Symbol in den Einstellungen",
                    "L'icona del menu HOME nelle Impostazioni",
                    "O ícone do menu HOME nos Ajustes",
                    "设置中的 HOME 菜单图标",
                    "Ayarlar'da HOME menüsü simgesi",
                ],
                texts: [
                    "Settings > About installs FlashNX's icon on the HOME Menu, or puts it back at the current version. An update of FlashNX now updates the icon too: its HOME Menu page kept the old number.",
                    "Réglages > À propos installe l'icône de FlashNX sur le menu HOME, ou la remet à la version actuelle. Une mise à jour de FlashNX met maintenant l'icône à jour aussi : sa page du menu HOME gardait l'ancien numéro.",
                    "Ajustes > Acerca de instala el icono de FlashNX en el menú HOME o lo pone en la versión actual. Ahora una actualización de FlashNX también actualiza el icono: su página del menú HOME seguía con el número anterior.",
                    "Настройки > «О программе» устанавливает значок FlashNX в меню HOME или обновляет его до текущей версии. Теперь обновление FlashNX обновляет и значок: на его странице в меню HOME оставался старый номер.",
                    "Einstellungen > Info installiert das FlashNX-Symbol im HOME-Menü oder bringt es auf die aktuelle Version. Ein Update von FlashNX aktualisiert jetzt auch das Symbol: Seine Seite im HOME-Menü zeigte noch die alte Nummer.",
                    "Impostazioni > Informazioni installa l'icona di FlashNX nel menu HOME o la riporta alla versione attuale. Ora un aggiornamento di FlashNX aggiorna anche l'icona: la sua pagina nel menu HOME mostrava ancora il vecchio numero.",
                    "Ajustes > Sobre instala o ícone do FlashNX no menu HOME ou o coloca na versão atual. Agora uma atualização do FlashNX também atualiza o ícone: a página dele no menu HOME mostrava o número antigo.",
                    "设置 > 关于 可将 FlashNX 图标安装到 HOME 菜单，或更新到当前版本。现在更新 FlashNX 时也会一并更新图标，此前它在 HOME 菜单中的页面一直显示旧版本号。",
                    "Ayarlar > Hakkında, FlashNX simgesini HOME menüsüne yükler ya da güncel sürüme getirir. Artık FlashNX güncellemesi simgeyi de güncelliyor: HOME menüsündeki sayfası eski numarayı gösteriyordu.",
                ],
            },
            Note {
                kind: Kind::Changed,
                titles: [
                    "Steadier motion on screen",
                    "Mouvement plus régulier à l'écran",
                    "Movimiento más regular en pantalla",
                    "Более ровное движение на экране",
                    "Gleichmäßigere Bewegung auf dem Bildschirm",
                    "Movimento più regolare sullo schermo",
                    "Movimento mais regular na tela",
                    "画面运动更平稳",
                    "Ekranda daha düzgün hareket",
                ],
                texts: [
                    "Each image of a game now stays on screen for the same number of refreshes, instead of one, then three.",
                    "Chaque image d'un jeu reste maintenant affichée le même nombre de rafraîchissements, au lieu d'une fois un, une fois trois.",
                    "Cada imagen de un juego se queda ahora en pantalla el mismo número de refrescos, en lugar de uno y luego tres.",
                    "Каждый кадр игры теперь держится на экране одинаковое число обновлений, а не то одно, то три.",
                    "Jedes Spielbild bleibt jetzt gleich viele Bildwiederholungen sichtbar statt mal eine, mal drei.",
                    "Ogni immagine di un gioco resta ora sullo schermo per lo stesso numero di aggiornamenti, invece di uno e poi tre.",
                    "Cada imagem de um jogo agora fica na tela pelo mesmo número de atualizações, em vez de uma e depois três.",
                    "游戏的每一帧现在在屏幕上停留相同次数的刷新，而不是时而一次、时而三次。",
                    "Bir oyunun her görüntüsü artık ekranda bazen bir, bazen üç yenileme yerine hep aynı sayıda yenileme boyunca kalıyor.",
                ],
            },
            Note {
                kind: Kind::Faster,
                titles: [
                    "Long loads go faster on Auto",
                    "Les longs chargements vont plus vite en Auto",
                    "Las cargas largas van más rápido en Auto",
                    "Долгие загрузки быстрее в режиме Auto",
                    "Lange Ladevorgänge sind mit Auto schneller",
                    "I caricamenti lunghi sono più veloci in Auto",
                    "Carregamentos longos ficam mais rápidos no Auto",
                    "Auto 模式下长时间加载更快",
                    "Uzun yüklemeler Auto modunda daha hızlı",
                ],
                texts: [
                    "When a game computes for a long time in one go, such as building a level, Auto raises the processor at once, then lowers it again. Super Mario Bros. Crossover enters a level in 0.7 s instead of 1 s.",
                    "Quand un jeu calcule longtemps d'un coup, par exemple pour construire un niveau, Auto accélère le processeur tout de suite, puis le ralentit à nouveau. Super Mario Bros. Crossover entre dans un niveau en 0,7 s au lieu de 1 s.",
                    "Cuando un juego calcula mucho tiempo de una vez, como al construir un nivel, Auto acelera el procesador al instante y luego lo vuelve a bajar. Super Mario Bros. Crossover entra en un nivel en 0,7 s en vez de 1 s.",
                    "Когда игра долго считает за один раз, например строит уровень, Auto сразу ускоряет процессор, а потом снова замедляет. Super Mario Bros. Crossover входит в уровень за 0,7 с вместо 1 с.",
                    "Wenn ein Spiel lange am Stück rechnet, etwa beim Aufbau eines Levels, beschleunigt Auto den Prozessor sofort und senkt ihn danach wieder. Super Mario Bros. Crossover betritt ein Level in 0,7 s statt 1 s.",
                    "Quando un gioco calcola a lungo in un colpo solo, come per costruire un livello, Auto accelera subito il processore e poi lo riabbassa. Super Mario Bros. Crossover entra in un livello in 0,7 s invece di 1 s.",
                    "Quando um jogo calcula por muito tempo de uma vez, como ao montar uma fase, o Auto acelera o processador na hora e depois o reduz de novo. Super Mario Bros. Crossover entra em uma fase em 0,7 s em vez de 1 s.",
                    "当游戏一次性长时间计算（例如构建关卡）时，Auto 会立即提高处理器频率，结束后再降回来。Super Mario Bros. Crossover 进入关卡只需 0.7 秒，而不是 1 秒。",
                    "Bir oyun tek seferde uzun süre hesaplama yaptığında, örneğin bir bölüm kurarken, Auto işlemciyi hemen hızlandırır, sonra yeniden yavaşlatır. Super Mario Bros. Crossover bir bölüme 1 sn yerine 0,7 sn'de giriyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Super Mario Bros. Crossover: castles and loading",
                    "Super Mario Bros. Crossover : châteaux et chargement",
                    "Super Mario Bros. Crossover: castillos y carga",
                    "Super Mario Bros. Crossover: замки и загрузка",
                    "Super Mario Bros. Crossover: Burgen und Laden",
                    "Super Mario Bros. Crossover: castelli e caricamento",
                    "Super Mario Bros. Crossover: castelos e carregamento",
                    "Super Mario Bros. Crossover：城堡与加载",
                    "Super Mario Bros. Crossover: kaleler ve yükleme",
                ],
                texts: [
                    "Castle levels stopped half-built, and the title screen sometimes froze for a minute at \"LOADING 125/126\". Both load now, the animated backgrounds show, and 1-4 in the Super Mario World skin no longer stutters.",
                    "Les niveaux château s'arrêtaient à moitié construits, et l'écran titre restait parfois bloqué une minute sur « LOADING 125/126 ». Les deux se chargent maintenant, les décors animés s'affichent et le 1-4 en skin Super Mario World ne saccade plus.",
                    "Los niveles de castillo se quedaban a medio construir, y la pantalla de título a veces se quedaba un minuto en «LOADING 125/126». Ahora ambos cargan, los fondos animados se ven y el 1-4 con el skin de Super Mario World ya no da tirones.",
                    "Уровни-замки останавливались недостроенными, а титульный экран иногда на минуту застревал на «LOADING 125/126». Теперь и то и другое загружается, анимированные фоны видны, а уровень 1-4 в скине Super Mario World больше не дёргается.",
                    "Burglevels blieben halb aufgebaut stehen, und der Titelbildschirm hing manchmal eine Minute bei „LOADING 125/126“. Beides lädt jetzt, die animierten Hintergründe sind zu sehen, und 1-4 im Super-Mario-World-Skin ruckelt nicht mehr.",
                    "I livelli del castello si fermavano a metà, e la schermata del titolo a volte restava ferma un minuto su «LOADING 125/126». Ora entrambi si caricano, gli sfondi animati si vedono e l'1-4 con la skin di Super Mario World non scatta più.",
                    "As fases de castelo paravam construídas pela metade, e a tela de título às vezes ficava parada um minuto em \"LOADING 125/126\". Agora os dois carregam, os cenários animados aparecem e a fase 1-4 com o skin de Super Mario World não engasga mais.",
                    "城堡关卡会停在搭建一半的状态，标题画面有时也会在“LOADING 125/126”卡住一分钟。现在两者都能正常加载，动态背景可以显示，Super Mario World 皮肤下的 1-4 也不再卡顿。",
                    "Kale bölümleri yarı kurulmuş halde duruyordu ve başlık ekranı bazen bir dakika boyunca \"LOADING 125/126\" ekranında kalıyordu. Artık ikisi de yükleniyor, hareketli arka planlar görünüyor ve Super Mario World görünümünde 1-4 artık takılmıyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Screen filters no longer darken",
                    "Les filtres d'écran n'assombrissent plus",
                    "Los filtros de pantalla ya no oscurecen",
                    "Фильтры экрана больше не затемняют",
                    "Bildschirmfilter dunkeln nicht mehr ab",
                    "I filtri dello schermo non scuriscono più",
                    "Os filtros de tela não escurecem mais",
                    "屏幕滤镜不再让画面变暗",
                    "Ekran filtreleri artık karartmıyor",
                ],
                texts: [
                    "Scanlines and CRT now show their lines, and the picture stays as bright as without a filter.",
                    "Lignes et CRT montrent maintenant leurs lignes, et l'image reste aussi claire que sans filtre.",
                    "Líneas y CRT ahora muestran sus líneas, y la imagen queda tan clara como sin filtro.",
                    "«Линии» и CRT теперь показывают линии, а картинка остаётся такой же яркой, как без фильтра.",
                    "Linien und CRT zeigen jetzt ihre Linien, und das Bild bleibt so hell wie ohne Filter.",
                    "Linee e CRT ora mostrano le loro linee, e l'immagine resta luminosa come senza filtro.",
                    "Linhas e CRT agora mostram as linhas, e a imagem fica tão clara quanto sem filtro.",
                    "“扫描线”和 CRT 现在会显示线条，画面亮度与不开滤镜时相同。",
                    "Çizgiler ve CRT artık çizgilerini gösteriyor ve görüntü filtresiz olduğu kadar parlak kalıyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Orange Roulette: clicks work again",
                    "Orange Roulette : les clics remarchent",
                    "Orange Roulette: los clics vuelven a funcionar",
                    "Orange Roulette: клики снова работают",
                    "Orange Roulette: Klicks gehen wieder",
                    "Orange Roulette: i clic funzionano di nuovo",
                    "Orange Roulette: os cliques voltam a funcionar",
                    "Orange Roulette：点击恢复正常",
                    "Orange Roulette: tıklamalar yine çalışıyor",
                ],
                texts: [
                    "After choosing Iron or Easy, \"Click screen to continue\" never moved on.",
                    "Après le choix d'Iron ou d'Easy, « Click screen to continue » ne passait jamais.",
                    "Tras elegir Iron o Easy, «Click screen to continue» nunca avanzaba.",
                    "После выбора Iron или Easy экран «Click screen to continue» никогда не пропускался.",
                    "Nach der Wahl von Iron oder Easy ging „Click screen to continue“ nie weiter.",
                    "Dopo aver scelto Iron o Easy, «Click screen to continue» non andava mai avanti.",
                    "Depois de escolher Iron ou Easy, \"Click screen to continue\" nunca avançava.",
                    "选择 Iron 或 Easy 后，“Click screen to continue” 一直无法继续。",
                    "Iron veya Easy seçildikten sonra \"Click screen to continue\" hiç ilerlemiyordu.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Curiously Strong All Night Long unblocked",
                    "Curiously Strong All Night Long débloqué",
                    "Curiously Strong All Night Long desbloqueado",
                    "Curiously Strong All Night Long идёт дальше",
                    "Curiously Strong All Night Long geht weiter",
                    "Curiously Strong All Night Long sbloccato",
                    "Curiously Strong All Night Long desbloqueado",
                    "Curiously Strong All Night Long 不再卡住",
                    "Curiously Strong All Night Long artık ilerliyor",
                ],
                texts: [
                    "Items dropped on the people outside the club now reach them, and the cut scenes that follow play to the end.",
                    "Les objets lâchés sur les gens devant le club leur parviennent, et les cinématiques qui suivent vont jusqu'au bout.",
                    "Los objetos que se sueltan sobre la gente frente al club ahora les llegan, y las escenas que siguen se reproducen hasta el final.",
                    "Предметы, брошенные на людей у клуба, теперь до них доходят, а следующие ролики проигрываются до конца.",
                    "Gegenstände, die man auf die Leute vor dem Club zieht, kommen jetzt an, und die folgenden Zwischensequenzen laufen bis zum Ende.",
                    "Gli oggetti lasciati sulle persone davanti al locale ora arrivano, e le scene che seguono vanno fino in fondo.",
                    "Os itens soltos sobre as pessoas na frente da boate agora chegam até elas, e as cenas seguintes vão até o fim.",
                    "拖到俱乐部门口人物身上的物品现在可以交给他们了，之后的过场动画也能完整播放。",
                    "Kulübün önündeki insanların üzerine bırakılan eşyalar artık onlara ulaşıyor ve ardından gelen ara sahneler sonuna kadar oynuyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Reva's Adventure EX: stage 9 ends",
                    "Reva's Adventure EX : le stade 9 se termine",
                    "Reva's Adventure EX: la fase 9 termina",
                    "Reva's Adventure EX: этап 9 завершается",
                    "Reva's Adventure EX: Stufe 9 endet",
                    "Reva's Adventure EX: il livello 9 finisce",
                    "Reva's Adventure EX: a fase 9 termina",
                    "Reva's Adventure EX：第 9 关可以结束了",
                    "Reva's Adventure EX: 9. bölüm bitiyor",
                ],
                texts: [
                    "After the three boxers, the stage never ended: the game finishes it only when it runs from a computer's disk or from its own site. FlashNX now tells it that it runs locally.",
                    "Après les trois boxeurs, le stade ne se terminait jamais : le jeu ne le termine que s'il tourne depuis le disque d'un ordinateur ou depuis son propre site. FlashNX lui indique maintenant qu'il tourne en local.",
                    "Tras los tres boxeadores, la fase no terminaba nunca: el juego solo la termina si se ejecuta desde el disco de un ordenador o desde su propio sitio. FlashNX ahora le indica que se ejecuta en local.",
                    "После трёх боксёров этап никогда не заканчивался: игра завершает его, только если запущена с диска компьютера или со своего сайта. Теперь FlashNX сообщает ей, что она запущена локально.",
                    "Nach den drei Boxern endete die Stufe nie: Das Spiel beendet sie nur, wenn es von der Festplatte eines Computers oder von seiner eigenen Website läuft. FlashNX teilt ihm jetzt mit, dass es lokal läuft.",
                    "Dopo i tre pugili il livello non finiva mai: il gioco lo conclude solo se gira dal disco di un computer o dal proprio sito. Ora FlashNX gli comunica che gira in locale.",
                    "Depois dos três boxeadores, a fase nunca terminava: o jogo só a termina quando roda a partir do disco de um computador ou do próprio site. Agora o FlashNX informa que ele está rodando localmente.",
                    "打倒三个拳击手后，这一关一直不结束：游戏只有在从电脑硬盘或自己的网站运行时才会结束这一关。现在 FlashNX 会告诉它是在本地运行。",
                    "Üç boksörden sonra bölüm hiç bitmiyordu: oyun bu bölümü yalnızca bir bilgisayarın diskinden ya da kendi sitesinden çalıştığında bitiriyor. FlashNX artık oyuna yerel olarak çalıştığını bildiriyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Learn 2 Fly: the penguin slides again",
                    "Learn 2 Fly : le pingouin glisse à nouveau",
                    "Learn 2 Fly: el pingüino vuelve a deslizarse",
                    "Learn 2 Fly: пингвин снова скользит",
                    "Learn 2 Fly: Der Pinguin rutscht wieder",
                    "Learn 2 Fly: il pinguino torna a scivolare",
                    "Learn 2 Fly: o pinguim volta a deslizar",
                    "Learn 2 Fly：企鹅又能滑下去了",
                    "Learn 2 Fly: penguen yeniden kayıyor",
                ],
                texts: [
                    "The penguin stayed at the top of the ramp. The game checks whether it touches the ground by mixing two drawings in a hidden picture, and FlashNX drew that mix as a plain drawing. It now mixes them as Flash does.",
                    "Le pingouin restait en haut du tremplin. Le jeu vérifie qu'il touche le sol en mélangeant deux dessins dans une image cachée, et FlashNX dessinait ce mélange comme un dessin normal. Il les mélange maintenant comme Flash.",
                    "El pingüino se quedaba en lo alto de la rampa. El juego comprueba si toca el suelo mezclando dos dibujos en una imagen oculta, y FlashNX dibujaba esa mezcla como un dibujo normal. Ahora los mezcla como Flash.",
                    "Пингвин оставался наверху трамплина. Игра проверяет, касается ли он земли, смешивая два рисунка в скрытой картинке, а FlashNX рисовал эту смесь как обычный рисунок. Теперь он смешивает их, как Flash.",
                    "Der Pinguin blieb oben auf der Rampe. Das Spiel prüft, ob er den Boden berührt, indem es zwei Zeichnungen in einem versteckten Bild mischt, und FlashNX zeichnete diese Mischung wie eine normale Zeichnung. Jetzt mischt es sie wie Flash.",
                    "Il pinguino restava in cima alla rampa. Il gioco controlla se tocca il suolo mescolando due disegni in un'immagine nascosta, e FlashNX disegnava quella miscela come un disegno normale. Ora li mescola come Flash.",
                    "O pinguim ficava no alto da rampa. O jogo verifica se ele toca o chão misturando dois desenhos numa imagem escondida, e o FlashNX desenhava essa mistura como um desenho normal. Agora ele os mistura como o Flash.",
                    "企鹅一直停在滑道顶端。游戏通过在一张隐藏图片中混合两幅图来判断企鹅是否着地，而 FlashNX 把这种混合当作普通绘制。现在它会像 Flash 一样混合。",
                    "Penguen rampanın tepesinde kalıyordu. Oyun, gizli bir resimde iki çizimi karıştırarak yere değip değmediğini kontrol ediyor, FlashNX ise bu karışımı normal bir çizim gibi çiziyordu. Artık onları Flash gibi karıştırıyor.",
                ],
            },
        ],
    },
    Release {
        version: "2.1.2",
        date: "2026-12-02",
        notes: &[
            Note {
                kind: Kind::Added,
                titles: [
                    "USB keyboard and mouse",
                    "Clavier et souris USB",
                    "Teclado y ratón USB",
                    "USB-клавиатура и мышь",
                    "USB-Tastatur und -Maus",
                    "Tastiera e mouse USB",
                    "Teclado e mouse USB",
                    "USB 键盘和鼠标",
                    "USB klavye ve fare",
                ],
                texts: [
                    "Plugged into the dock or a USB-C adapter, a USB keyboard types in games, in the keyboard language set on the console, and a USB mouse points, clicks and scrolls. Both also work in the menus.",
                    "Branché sur le dock ou un adaptateur USB-C, un clavier USB tape dans les jeux, dans la langue de clavier réglée sur la console, et une souris USB pointe, clique et fait défiler. Les deux marchent aussi dans les menus.",
                    "Conectado al dock o a un adaptador USB-C, un teclado USB escribe en los juegos, con el idioma de teclado ajustado en la consola, y un ratón USB apunta, hace clic y desplaza. Ambos funcionan también en los menús.",
                    "Подключённая к доку или к переходнику USB-C USB-клавиатура печатает в играх на языке клавиатуры, выбранном в консоли, а USB-мышь наводит, нажимает и прокручивает. Обе работают и в меню.",
                    "Am Dock oder an einem USB-C-Adapter angeschlossen tippt eine USB-Tastatur in Spielen, im an der Konsole eingestellten Tastaturlayout, und eine USB-Maus zeigt, klickt und scrollt. Beide funktionieren auch in den Menüs.",
                    "Collegata al dock o a un adattatore USB-C, una tastiera USB scrive nei giochi, nella lingua di tastiera impostata sulla console, e un mouse USB punta, clicca e scorre. Entrambi funzionano anche nei menu.",
                    "Ligado ao dock ou a um adaptador USB-C, um teclado USB digita nos jogos, no idioma de teclado definido no console, e um mouse USB aponta, clica e rola. Os dois também funcionam nos menus.",
                    "接在底座或 USB-C 转接器上的 USB 键盘可以在游戏中打字，使用主机设置的键盘语言；USB 鼠标可以指向、点击和滚动。两者在菜单中也能使用。",
                    "Dock'a veya bir USB-C adaptörüne takılan USB klavye, konsolda ayarlı klavye dilinde oyunlara yazar; USB fare ise işaret eder, tıklar ve kaydırır. İkisi menülerde de çalışır.",
                ],
            },
            Note {
                kind: Kind::Added,
                titles: [
                    "Erase a game's save",
                    "Effacer la sauvegarde d'un jeu",
                    "Borrar la partida de un juego",
                    "Удаление сохранения игры",
                    "Spielstand eines Spiels löschen",
                    "Cancellare il salvataggio di un gioco",
                    "Apagar o save de um jogo",
                    "删除游戏存档",
                    "Bir oyunun kaydını silme",
                ],
                texts: [
                    "In a game's options, just above Delete game. The game, its controls and its cover stay.",
                    "Dans les options d'un jeu, juste au-dessus de Supprimer le jeu. Le jeu, ses touches et sa jaquette restent.",
                    "En las opciones de un juego, justo encima de Borrar juego. El juego, sus controles y su portada se quedan.",
                    "В параметрах игры, прямо над пунктом «Удалить игру». Сама игра, её управление и обложка остаются.",
                    "In den Optionen eines Spiels, direkt über Spiel löschen. Das Spiel, seine Steuerung und sein Cover bleiben.",
                    "Nelle opzioni di un gioco, subito sopra Elimina gioco. Il gioco, i suoi comandi e la sua copertina restano.",
                    "Nas opções de um jogo, logo acima de Excluir jogo. O jogo, seus controles e sua capa continuam.",
                    "在游戏选项中，“删除游戏”的正上方。游戏本身、按键设置和封面都会保留。",
                    "Oyunun seçeneklerinde, Oyunu sil'in hemen üstünde. Oyun, kontrolleri ve kapağı kalır.",
                ],
            },
            Note {
                kind: Kind::Added,
                titles: [
                    "What's new",
                    "Quoi de neuf",
                    "Novedades",
                    "Что нового",
                    "Neuigkeiten",
                    "Novità",
                    "Novidades",
                    "更新内容",
                    "Yenilikler",
                ],
                texts: [
                    "This section of Settings. After an update, a gold dot on Settings and here marks the new version until you open it.",
                    "Cette section des Réglages. Après une mise à jour, un point doré sur Réglages et ici signale la nouvelle version jusqu'à ce que tu l'ouvres.",
                    "Esta sección de Ajustes. Tras una actualización, un punto dorado en Ajustes y aquí señala la versión nueva hasta que la abras.",
                    "Этот раздел настроек. После обновления золотая точка на вкладке «Настройки» и здесь отмечает новую версию, пока вы её не откроете.",
                    "Dieser Bereich der Einstellungen. Nach einem Update zeigt ein goldener Punkt an Einstellungen und hier die neue Version an, bis du sie öffnest.",
                    "Questa sezione delle Impostazioni. Dopo un aggiornamento, un punto dorato su Impostazioni e qui segnala la nuova versione finché non la apri.",
                    "Esta seção dos Ajustes. Depois de uma atualização, um ponto dourado em Ajustes e aqui marca a versão nova até você abri-la.",
                    "就是设置中的这一栏。更新后，“设置”和这里会出现金色圆点，打开后消失。",
                    "Ayarlar'daki bu bölüm. Bir güncellemeden sonra yeni sürüm, sen açana kadar Ayarlar'da ve burada altın renkli bir noktayla işaretlenir.",
                ],
            },
            Note {
                kind: Kind::Changed,
                titles: [
                    "Every Flashpoint result",
                    "Tous les résultats Flashpoint",
                    "Todos los resultados de Flashpoint",
                    "Все результаты Flashpoint",
                    "Alle Flashpoint-Ergebnisse",
                    "Tutti i risultati di Flashpoint",
                    "Todos os resultados do Flashpoint",
                    "完整的 Flashpoint 搜索结果",
                    "Tüm Flashpoint sonuçları",
                ],
                texts: [
                    "A search no longer stops at 60 games: the rest loads as you scroll down, with a counter and a bar at the top.",
                    "Une recherche ne s'arrête plus à 60 jeux\u{a0}: la suite se charge quand tu descends, avec un compteur et une barre en haut.",
                    "Una búsqueda ya no se detiene en 60 juegos: el resto se carga al bajar, con un contador y una barra arriba.",
                    "Поиск больше не останавливается на 60 играх: остальные загружаются при прокрутке вниз, со счётчиком и полосой вверху.",
                    "Eine Suche hört nicht mehr bei 60 Spielen auf: Der Rest lädt beim Herunterscrollen, mit Zähler und Balken oben.",
                    "Una ricerca non si ferma più a 60 giochi: il resto si carica scorrendo in basso, con un contatore e una barra in alto.",
                    "Uma busca não para mais em 60 jogos: o resto carrega conforme você desce, com um contador e uma barra no topo.",
                    "搜索不再只显示 60 个游戏：向下滚动时会继续加载，顶部有计数和进度条。",
                    "Bir arama artık 60 oyunda durmuyor: aşağı kaydırdıkça gerisi yüklenir, üstte bir sayaç ve çubuk görünür.",
                ],
            },
            Note {
                kind: Kind::Changed,
                titles: [
                    "Search by website",
                    "Recherche par site",
                    "Búsqueda por sitio web",
                    "Поиск по сайту",
                    "Suche nach Website",
                    "Ricerca per sito",
                    "Busca por site",
                    "按网站搜索",
                    "Siteye göre arama",
                ],
                texts: [
                    "One word such as coolmath or armorgames also finds the games Flashpoint took from that site.",
                    "Un mot comme coolmath ou armorgames trouve aussi les jeux que Flashpoint a pris sur ce site.",
                    "Una palabra como coolmath o armorgames también encuentra los juegos que Flashpoint tomó de ese sitio.",
                    "Одно слово, например coolmath или armorgames, находит и игры, которые Flashpoint взял с этого сайта.",
                    "Ein Wort wie coolmath oder armorgames findet auch die Spiele, die Flashpoint von dieser Seite übernommen hat.",
                    "Una parola come coolmath o armorgames trova anche i giochi che Flashpoint ha preso da quel sito.",
                    "Uma palavra como coolmath ou armorgames também encontra os jogos que o Flashpoint pegou desse site.",
                    "输入 coolmath 或 armorgames 这样的单词，也能找到 Flashpoint 从该网站收录的游戏。",
                    "coolmath veya armorgames gibi tek bir kelime, Flashpoint'in o siteden aldığı oyunları da bulur.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Crazy Penguin Catapult keeps its progress",
                    "Crazy Penguin Catapult garde sa progression",
                    "Crazy Penguin Catapult guarda tu progreso",
                    "Crazy Penguin Catapult сохраняет прогресс",
                    "Crazy Penguin Catapult behält den Fortschritt",
                    "Crazy Penguin Catapult conserva i progressi",
                    "Crazy Penguin Catapult guarda o progresso",
                    "Crazy Penguin Catapult 会保存进度",
                    "Crazy Penguin Catapult ilerlemeyi saklıyor",
                ],
                texts: [
                    "It saves after each level won, and starts about 10 seconds sooner.",
                    "Il sauvegarde après chaque niveau gagné et démarre environ 10 secondes plus tôt.",
                    "Guarda tras cada nivel ganado y arranca unos 10 segundos antes.",
                    "Игра сохраняется после каждого пройденного уровня и запускается примерно на 10 секунд быстрее.",
                    "Es speichert nach jedem gewonnenen Level und startet etwa 10 Sekunden schneller.",
                    "Salva dopo ogni livello vinto e parte circa 10 secondi prima.",
                    "Ele salva após cada fase vencida e abre cerca de 10 segundos mais rápido.",
                    "每赢一关都会存档，启动也快了约 10 秒。",
                    "Kazanılan her bölümden sonra kaydeder ve yaklaşık 10 saniye daha erken açılır.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "G Sensor starts",
                    "G Sensor démarre",
                    "G Sensor arranca",
                    "G Sensor запускается",
                    "G Sensor startet",
                    "G Sensor parte",
                    "G Sensor abre",
                    "G Sensor 可以启动了",
                    "G Sensor açılıyor",
                ],
                texts: [
                    "It no longer refuses to start. It still waits about 10 seconds first, as in a browser.",
                    "Il ne refuse plus de démarrer. Il attend toujours une dizaine de secondes avant, comme dans un navigateur.",
                    "Ya no se niega a arrancar. Sigue esperando unos 10 segundos antes, como en un navegador.",
                    "Игра больше не отказывается запускаться. Как и в браузере, она сначала ждёт около 10 секунд.",
                    "Es verweigert den Start nicht mehr. Wie im Browser wartet es vorher noch etwa 10 Sekunden.",
                    "Non si rifiuta più di partire. Aspetta comunque circa 10 secondi prima, come in un browser.",
                    "Ele não se recusa mais a abrir. Ainda espera cerca de 10 segundos antes, como num navegador.",
                    "不再拒绝启动。和在浏览器中一样，它仍会先等待约 10 秒。",
                    "Artık açılmayı reddetmiyor. Tarayıcıda olduğu gibi önce yaklaşık 10 saniye bekliyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "3D games show their textures",
                    "Les jeux en 3D affichent leurs textures",
                    "Los juegos en 3D muestran sus texturas",
                    "3D-игры показывают свои текстуры",
                    "3D-Spiele zeigen ihre Texturen",
                    "I giochi 3D mostrano le loro texture",
                    "Jogos 3D mostram suas texturas",
                    "3D 游戏显示纹理",
                    "3D oyunlar dokularını gösteriyor",
                ],
                texts: [
                    "The pictures that 3D games lay on Flash's triangles now show, with their perspective: Police Car Drift's car and scenery are no longer smeared white.",
                    "Les images que les jeux en 3D posent sur les triangles de Flash s'affichent maintenant, avec leur perspective\u{a0}: la voiture et le décor de Police Car Drift ne sont plus barbouillés de blanc.",
                    "Las imágenes que los juegos en 3D colocan sobre los triángulos de Flash ahora se ven, con su perspectiva: el coche y el escenario de Police Car Drift ya no salen manchados de blanco.",
                    "Изображения, которые 3D-игры накладывают на треугольники Flash, теперь видны, с перспективой: машина и декорации Police Car Drift больше не залиты белым.",
                    "Die Bilder, die 3D-Spiele auf die Dreiecke von Flash legen, erscheinen jetzt mit ihrer Perspektive: Auto und Kulisse von Police Car Drift sind nicht mehr weiß verschmiert.",
                    "Le immagini che i giochi 3D applicano ai triangoli di Flash ora si vedono, con la loro prospettiva: l'auto e lo scenario di Police Car Drift non sono più macchiati di bianco.",
                    "As imagens que os jogos 3D aplicam nos triângulos do Flash agora aparecem, com perspectiva: o carro e o cenário de Police Car Drift não saem mais borrados de branco.",
                    "3D 游戏贴在 Flash 三角形上的图像现在会带透视显示：Police Car Drift 的赛车和场景不再是一片白色。",
                    "3D oyunların Flash üçgenlerine yerleştirdiği görüntüler artık perspektifleriyle görünüyor: Police Car Drift'in arabası ve dekoru artık beyaza bulanmış değil.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Pictures and gradients as in Flash",
                    "Images et dégradés comme dans Flash",
                    "Imágenes y degradados como en Flash",
                    "Изображения и градиенты как во Flash",
                    "Bilder und Verläufe wie in Flash",
                    "Immagini e sfumature come in Flash",
                    "Imagens e degradês como no Flash",
                    "图像和渐变与 Flash 一致",
                    "Görüntüler ve geçişler Flash'taki gibi",
                ],
                texts: [
                    "Half-transparent parts of pictures (soft edges, shadows, glows) were too dark, and off-centre gradients were shifted (Runouw's logo in Super Mario 63). Both now look as in Flash.",
                    "Les parties translucides des images (bords adoucis, ombres, halos) sortaient trop sombres et les dégradés décentrés étaient décalés (logo de Runouw dans Super Mario 63). Tout s'affiche comme dans Flash.",
                    "Las partes translúcidas de las imágenes (bordes suaves, sombras, halos) salían demasiado oscuras y los degradados descentrados se desplazaban (logo de Runouw en Super Mario 63). Ahora todo se ve como en Flash.",
                    "Полупрозрачные части изображений (мягкие края, тени, свечение) были слишком тёмными, а смещённые градиенты сдвигались (логотип Runouw в Super Mario 63). Теперь всё как во Flash.",
                    "Halbtransparente Bildteile (weiche Kanten, Schatten, Leuchten) waren zu dunkel, und versetzte Verläufe waren verschoben (Runouw-Logo in Super Mario 63). Jetzt sieht alles aus wie in Flash.",
                    "Le parti semitrasparenti delle immagini (bordi sfumati, ombre, aloni) erano troppo scure e le sfumature decentrate erano spostate (logo di Runouw in Super Mario 63). Ora tutto appare come in Flash.",
                    "As partes translúcidas das imagens (bordas suaves, sombras, brilhos) saíam escuras demais e os degradês descentralizados ficavam deslocados (logo da Runouw em Super Mario 63). Agora tudo aparece como no Flash.",
                    "图像的半透明部分（柔和边缘、阴影、光晕）之前过暗，偏心渐变也会错位（《Super Mario 63》的 Runouw 标志）。现在都与 Flash 一致。",
                    "Görüntülerin yarı saydam kısımları (yumuşak kenarlar, gölgeler, parlamalar) fazla koyuydu, kaydırılmış geçişler de kayıyordu (Super Mario 63'teki Runouw logosu). Artık hepsi Flash'taki gibi.",
                ],
            },
            Note {
                kind: Kind::Faster,
                titles: [
                    "3D games draw faster",
                    "Les jeux en 3D se dessinent plus vite",
                    "Los juegos en 3D se dibujan más rápido",
                    "3D-игры рисуются быстрее",
                    "3D-Spiele zeichnen schneller",
                    "I giochi 3D si disegnano più in fretta",
                    "Jogos 3D desenham mais rápido",
                    "3D 游戏绘制更快",
                    "3D oyunlar daha hızlı çiziliyor",
                ],
                texts: [
                    "Games drawn with triangles, such as Police Car Drift and 3D Mario Racing, draw their picture twice as fast. They are still slow: their 3D engines run in ActionScript.",
                    "Les jeux dessinés avec des triangles, comme Police Car Drift et 3D Mario Racing, affichent leur image deux fois plus vite. Ils restent lents\u{a0}: leur moteur 3D tourne en ActionScript.",
                    "Los juegos dibujados con triángulos, como Police Car Drift y 3D Mario Racing, muestran su imagen el doble de rápido. Siguen siendo lentos: su motor 3D funciona en ActionScript.",
                    "Игры, рисующие треугольниками, такие как Police Car Drift и 3D Mario Racing, выводят картинку вдвое быстрее. Они всё ещё медленные: их 3D-движки работают на ActionScript.",
                    "Spiele, die mit Dreiecken zeichnen, etwa Police Car Drift und 3D Mario Racing, bauen ihr Bild doppelt so schnell auf. Sie bleiben langsam: Ihre 3D-Engines laufen in ActionScript.",
                    "I giochi disegnati con triangoli, come Police Car Drift e 3D Mario Racing, mostrano l'immagine il doppio più in fretta. Restano lenti: i loro motori 3D girano in ActionScript.",
                    "Jogos desenhados com triângulos, como Police Car Drift e 3D Mario Racing, mostram a imagem duas vezes mais rápido. Continuam lentos: seus motores 3D rodam em ActionScript.",
                    "用三角形绘制的游戏（如 Police Car Drift 和 3D Mario Racing），画面绘制速度提高一倍。它们仍然较慢：其 3D 引擎运行在 ActionScript 中。",
                    "Police Car Drift ve 3D Mario Racing gibi üçgenlerle çizilen oyunlar görüntülerini iki kat hızlı çiziyor. Hâlâ yavaşlar: 3D motorları ActionScript'te çalışıyor.",
                ],
            },
        ],
    },
    Release {
        version: "2.1.1",
        date: "2026-11-19",
        notes: &[
            Note {
                kind: Kind::Added,
                titles: [
                    "Smooth edges",
                    "Bords lissés",
                    "Bordes suavizados",
                    "Сглаженные края",
                    "Glatte Kanten",
                    "Bordi smussati",
                    "Bordas suavizadas",
                    "边缘平滑",
                    "Yumuşak kenarlar",
                ],
                texts: [
                    "Shapes and text are smoothed as in Flash. The Antialiasing switch, in Screen, turns it off for a game that slows down.",
                    "Les formes et le texte sont lissés comme dans Flash. L'interrupteur Anticrénelage, dans Écran, le coupe pour un jeu qui ralentit.",
                    "Las formas y el texto se suavizan como en Flash. El interruptor Suavizado de bordes, en Imagen, lo apaga para un juego que se ralentiza.",
                    "Фигуры и текст сглаживаются, как во Flash. Переключатель «Сглаживание» в разделе «Изображение» отключает его для игры, которая тормозит.",
                    "Formen und Text werden wie in Flash geglättet. Der Schalter Kantenglättung unter Bildschirm schaltet das für ein Spiel ab, das dadurch langsamer wird.",
                    "Forme e testo sono smussati come in Flash. L'interruttore Antialiasing, in Immagine, lo disattiva per un gioco che rallenta.",
                    "Formas e texto são suavizados como no Flash. A chave Antisserrilhado, em Imagem, desliga isso para um jogo que fica lento.",
                    "图形和文字会像在 Flash 中一样平滑显示。如果游戏因此变慢，可在“屏幕”中关闭“抗锯齿”。",
                    "Şekiller ve yazılar Flash'taki gibi yumuşatılıyor. Görüntü içindeki Kenar yumuşatma anahtarı, yavaşlayan bir oyun için bunu kapatır.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Import shows its pictures again",
                    "Importer montre de nouveau ses images",
                    "Importar vuelve a mostrar sus imágenes",
                    "«Загрузка» снова показывает картинки",
                    "Import zeigt wieder seine Bilder",
                    "Importa mostra di nuovo le immagini",
                    "Importar volta a mostrar as imagens",
                    "“导入”重新显示图片",
                    "Aktar yine resimlerini gösteriyor",
                ],
                texts: [
                    "The shelves and the screenshots in a game's details came from a Flashpoint server that has closed.",
                    "Les étagères et les captures des détails d'un jeu venaient d'un serveur Flashpoint qui a fermé.",
                    "Los estantes y las capturas de los detalles de un juego venían de un servidor de Flashpoint que cerró.",
                    "Полки и скриншоты в описании игры шли с сервера Flashpoint, который закрылся.",
                    "Die Regale und die Screenshots in den Details eines Spiels kamen von einem Flashpoint-Server, der abgeschaltet wurde.",
                    "Gli scaffali e le schermate nei dettagli di un gioco venivano da un server di Flashpoint che ha chiuso.",
                    "As prateleiras e as capturas nos detalhes de um jogo vinham de um servidor do Flashpoint que foi desativado.",
                    "货架和游戏详情中的截图来自一个已关闭的 Flashpoint 服务器。",
                    "Raflar ve oyun ayrıntılarındaki ekran görüntüleri, kapanan bir Flashpoint sunucusundan geliyordu.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Games locked to their website start again",
                    "Les jeux liés à leur site démarrent de nouveau",
                    "Los juegos atados a su web vuelven a arrancar",
                    "Игры, привязанные к своему сайту, снова запускаются",
                    "Spiele mit Seitensperre starten wieder",
                    "I giochi legati al proprio sito ripartono",
                    "Jogos presos ao próprio site voltam a abrir",
                    "限定网站的游戏可以重新启动",
                    "Kendi sitesine kilitli oyunlar yine açılıyor",
                ],
                texts: [
                    "Some games refuse to start anywhere but on their own site; FlashNX now gives them the address of their page.",
                    "Certains jeux refusent de démarrer ailleurs que sur leur site\u{a0}; FlashNX leur donne maintenant l'adresse de leur page.",
                    "Algunos juegos se niegan a arrancar fuera de su propio sitio; FlashNX ahora les da la dirección de su página.",
                    "Некоторые игры запускаются только на своём сайте; теперь FlashNX сообщает им адрес их страницы.",
                    "Manche Spiele starten nur auf ihrer eigenen Website; FlashNX gibt ihnen jetzt die Adresse ihrer Seite.",
                    "Alcuni giochi si rifiutano di partire fuori dal loro sito; ora FlashNX dà loro l'indirizzo della loro pagina.",
                    "Alguns jogos se recusam a abrir fora do próprio site; agora o FlashNX passa a eles o endereço da página.",
                    "有些游戏只肯在自己的网站上运行；现在 FlashNX 会把网页地址告诉它们。",
                    "Bazı oyunlar kendi siteleri dışında açılmayı reddeder; FlashNX artık onlara sayfalarının adresini veriyor.",
                ],
            },
        ],
    },
    Release {
        version: "2.1.0",
        date: "2026-11-11",
        notes: &[
            Note {
                kind: Kind::Added,
                titles: [
                    "1080p on a TV",
                    "1080p sur la télé",
                    "1080p en la tele",
                    "1080p на телевизоре",
                    "1080p am Fernseher",
                    "1080p sulla TV",
                    "1080p na TV",
                    "电视上的 1080p",
                    "Televizyonda 1080p",
                ],
                texts: [
                    "Docked, games are drawn at 1920x1080 instead of being stretched from 720p: sharper lines and text.",
                    "Sur le dock, les jeux sont dessinés en 1920x1080 au lieu d'être étirés depuis le 720p\u{a0}: traits et texte plus nets.",
                    "En el dock, los juegos se dibujan a 1920x1080 en vez de estirarse desde 720p: líneas y texto más nítidos.",
                    "В доке игры рисуются в 1920x1080, а не растягиваются из 720p: линии и текст чётче.",
                    "Im Dock werden Spiele in 1920x1080 gezeichnet, statt aus 720p hochgezogen zu werden: schärfere Linien und Texte.",
                    "Nel dock, i giochi sono disegnati a 1920x1080 invece di essere allungati da 720p: linee e testo più nitidi.",
                    "No dock, os jogos são desenhados em 1920x1080 em vez de esticados a partir de 720p: linhas e texto mais nítidos.",
                    "接上底座时，游戏以 1920x1080 绘制，而不是从 720p 拉伸：线条和文字更清晰。",
                    "Dock'tayken oyunlar 720p'den gerilmek yerine 1920x1080'de çiziliyor: çizgiler ve yazılar daha net.",
                ],
            },
            Note {
                kind: Kind::Added,
                titles: [
                    "A spinner while a game loads",
                    "Une roue pendant le chargement",
                    "Un indicador mientras carga un juego",
                    "Индикатор при загрузке игры",
                    "Ein Ladekreis beim Laden",
                    "Una rotella mentre il gioco carica",
                    "Um indicador enquanto o jogo carrega",
                    "加载时的转圈提示",
                    "Oyun yüklenirken dönen simge",
                ],
                texts: [
                    "A game that computes or loads for several seconds no longer looks frozen: a spinner turns in a corner.",
                    "Un jeu qui calcule ou charge pendant plusieurs secondes n'a plus l'air figé\u{a0}: une roue tourne dans un coin.",
                    "Un juego que calcula o carga durante varios segundos ya no parece congelado: un indicador gira en una esquina.",
                    "Игра, которая несколько секунд что-то считает или загружает, больше не выглядит зависшей: в углу крутится индикатор.",
                    "Ein Spiel, das mehrere Sekunden rechnet oder lädt, wirkt nicht mehr eingefroren: In einer Ecke dreht sich ein Kreis.",
                    "Un gioco che calcola o carica per diversi secondi non sembra più bloccato: una rotella gira in un angolo.",
                    "Um jogo que calcula ou carrega por vários segundos não parece mais travado: um indicador gira num canto.",
                    "游戏计算或加载数秒时不再像卡死一样：角落里会有一个转圈图标。",
                    "Birkaç saniye hesaplayan ya da yükleyen bir oyun artık donmuş gibi görünmüyor: bir köşede bir simge dönüyor.",
                ],
            },
            Note {
                kind: Kind::Added,
                titles: [
                    "Missing covers",
                    "Jaquettes manquantes",
                    "Portadas que faltan",
                    "Недостающие обложки",
                    "Fehlende Cover",
                    "Copertine mancanti",
                    "Capas faltando",
                    "缺少的封面",
                    "Eksik kapaklar",
                ],
                texts: [
                    "Settings > Library > Missing covers finds a cover for every game that has none.",
                    "Réglages > Bibliothèque > Jaquettes manquantes trouve une jaquette pour chaque jeu qui n'en a pas.",
                    "Ajustes > Biblioteca > Portadas que faltan encuentra una portada para cada juego que no tiene.",
                    "Настройки > Библиотека > Недостающие обложки находит обложку для каждой игры, у которой её нет.",
                    "Einstellungen > Bibliothek > Fehlende Cover findet ein Cover für jedes Spiel, das keins hat.",
                    "Impostazioni > Libreria > Copertine mancanti trova una copertina per ogni gioco che non ce l'ha.",
                    "Ajustes > Biblioteca > Capas faltando encontra uma capa para cada jogo que não tem.",
                    "设置 > 游戏库 > 缺少的封面 会为每个没有封面的游戏找到封面。",
                    "Ayarlar > Kütüphane > Eksik kapaklar, kapağı olmayan her oyuna bir kapak bulur.",
                ],
            },
            Note {
                kind: Kind::Added,
                titles: [
                    "Translated descriptions",
                    "Descriptions traduites",
                    "Descripciones traducidas",
                    "Перевод описаний",
                    "Übersetzte Beschreibungen",
                    "Descrizioni tradotte",
                    "Descrições traduzidas",
                    "翻译游戏简介",
                    "Çevrilen açıklamalar",
                ],
                texts: [
                    "In a Flashpoint game's details, X translates its description into the language of the interface.",
                    "Dans les détails d'un jeu Flashpoint, X traduit sa description dans la langue de l'interface.",
                    "En los detalles de un juego de Flashpoint, X traduce su descripción al idioma de la interfaz.",
                    "В описании игры Flashpoint кнопка X переводит текст на язык интерфейса.",
                    "In den Details eines Flashpoint-Spiels übersetzt X die Beschreibung in die Sprache der Oberfläche.",
                    "Nei dettagli di un gioco Flashpoint, X traduce la descrizione nella lingua dell'interfaccia.",
                    "Nos detalhes de um jogo do Flashpoint, X traduz a descrição para o idioma da interface.",
                    "在 Flashpoint 游戏详情中，按 X 可将简介翻译成界面语言。",
                    "Bir Flashpoint oyununun ayrıntılarında X, açıklamayı arayüz diline çevirir.",
                ],
            },
            Note {
                kind: Kind::Changed,
                titles: [
                    "Overclock: Auto",
                    "Overclock\u{a0}: Auto",
                    "Overclock: Auto",
                    "Разгон: Авто",
                    "Overclock: Auto",
                    "Overclock: Auto",
                    "Overclock: Auto",
                    "超频：自动",
                    "Overclock: Otomatik",
                ],
                texts: [
                    "Auto also speeds the console up when the picture judders, not only when the game slows down.",
                    "Auto accélère aussi la console quand l'image saccade, pas seulement quand le jeu ralentit.",
                    "Auto también acelera la consola cuando la imagen da tirones, no solo cuando el juego va lento.",
                    "Режим «Авто» ускоряет консоль и тогда, когда картинка дёргается, а не только когда игра замедляется.",
                    "Auto beschleunigt die Konsole auch, wenn das Bild ruckelt, nicht nur, wenn das Spiel langsamer wird.",
                    "Auto accelera la console anche quando l'immagine scatta, non solo quando il gioco rallenta.",
                    "Auto também acelera o console quando a imagem engasga, não só quando o jogo fica lento.",
                    "画面卡顿时，“自动”也会提升主机频率，而不只是在游戏变慢时。",
                    "Otomatik, yalnızca oyun yavaşladığında değil, görüntü takıldığında da konsolu hızlandırır.",
                ],
            },
            Note {
                kind: Kind::Faster,
                titles: [
                    "Many games run faster",
                    "Beaucoup de jeux tournent plus vite",
                    "Muchos juegos van más rápido",
                    "Многие игры работают быстрее",
                    "Viele Spiele laufen schneller",
                    "Molti giochi sono più veloci",
                    "Muitos jogos rodam mais rápido",
                    "许多游戏运行更快",
                    "Birçok oyun daha hızlı",
                ],
                texts: [
                    "Glow effects, games that draw their shapes from code, physics games such as Happy Wheels, and games compiled from C or C++.",
                    "Effets de lueur, jeux qui dessinent leurs formes par le code, jeux de physique comme Happy Wheels, et jeux compilés depuis le C ou le C++.",
                    "Efectos de brillo, juegos que dibujan sus formas por código, juegos de física como Happy Wheels y juegos compilados desde C o C++.",
                    "Эффекты свечения, игры, рисующие фигуры кодом, физические игры вроде Happy Wheels и игры, собранные из C или C++.",
                    "Leuchteffekte, Spiele, die ihre Formen per Code zeichnen, Physikspiele wie Happy Wheels und aus C oder C++ kompilierte Spiele.",
                    "Effetti di bagliore, giochi che disegnano le forme via codice, giochi di fisica come Happy Wheels e giochi compilati da C o C++.",
                    "Efeitos de brilho, jogos que desenham formas por código, jogos de física como Happy Wheels e jogos compilados de C ou C++.",
                    "发光特效、用代码绘制图形的游戏、Happy Wheels 等物理游戏，以及由 C 或 C++ 编译的游戏。",
                    "Parlama efektleri, şekillerini kodla çizen oyunlar, Happy Wheels gibi fizik oyunları ve C ya da C++'tan derlenen oyunlar.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Super Mario Bros. Crossover plays",
                    "Super Mario Bros. Crossover est jouable",
                    "Super Mario Bros. Crossover es jugable",
                    "Super Mario Bros. Crossover работает",
                    "Super Mario Bros. Crossover läuft",
                    "Super Mario Bros. Crossover è giocabile",
                    "Super Mario Bros. Crossover funciona",
                    "Super Mario Bros. Crossover 可以玩了",
                    "Super Mario Bros. Crossover oynanıyor",
                ],
                texts: [
                    "It starts, plays, and its emulated console music runs smoothly.",
                    "Il démarre, se joue, et sa musique de console émulée est fluide.",
                    "Arranca, se juega y su música de consola emulada suena fluida.",
                    "Игра запускается, в неё можно играть, а эмулированная музыка консолей звучит плавно.",
                    "Es startet, ist spielbar, und seine emulierte Konsolenmusik läuft flüssig.",
                    "Parte, si gioca e la sua musica da console emulata scorre fluida.",
                    "Ele abre, dá para jogar, e a música de console emulada toca sem engasgos.",
                    "可以启动和游玩，模拟的主机音乐也播放流畅。",
                    "Açılıyor, oynanıyor ve öykünülen konsol müzikleri akıcı çalıyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Alien Unlock, Ben 10, Powerpuff Girls Z",
                    "Alien Unlock, Ben 10, Powerpuff Girls Z",
                    "Alien Unlock, Ben 10, Powerpuff Girls Z",
                    "Alien Unlock, Ben 10, Powerpuff Girls Z",
                    "Alien Unlock, Ben 10, Powerpuff Girls Z",
                    "Alien Unlock, Ben 10, Powerpuff Girls Z",
                    "Alien Unlock, Ben 10, Powerpuff Girls Z",
                    "Alien Unlock、Ben 10、Powerpuff Girls Z",
                    "Alien Unlock, Ben 10, Powerpuff Girls Z",
                ],
                texts: [
                    "Alien Unlock 1 and 2 no longer freeze, Ben 10 Omniverse Collection's text sits in place, and Super Mix Z's bubbles come in its levels.",
                    "Alien Unlock 1 et 2 ne se figent plus, le texte de Ben 10 Omniverse Collection est à sa place et les bulles de Super Mix Z arrivent dans ses niveaux.",
                    "Alien Unlock 1 y 2 ya no se congelan, el texto de Ben 10 Omniverse Collection está en su sitio y las burbujas de Super Mix Z aparecen en sus niveles.",
                    "Alien Unlock 1 и 2 больше не зависают, текст в Ben 10 Omniverse Collection стоит на месте, а пузыри Super Mix Z появляются на уровнях.",
                    "Alien Unlock 1 und 2 frieren nicht mehr ein, der Text von Ben 10 Omniverse Collection sitzt richtig, und die Blasen von Super Mix Z erscheinen in den Levels.",
                    "Alien Unlock 1 e 2 non si bloccano più, il testo di Ben 10 Omniverse Collection è al suo posto e le bolle di Super Mix Z arrivano nei livelli.",
                    "Alien Unlock 1 e 2 não travam mais, o texto de Ben 10 Omniverse Collection fica no lugar e as bolhas de Super Mix Z aparecem nas fases.",
                    "Alien Unlock 1 和 2 不再卡住，Ben 10 Omniverse Collection 的文字位置正确，Super Mix Z 的关卡中会出现泡泡。",
                    "Alien Unlock 1 ve 2 artık donmuyor, Ben 10 Omniverse Collection'ın yazıları yerinde duruyor ve Super Mix Z'nin baloncukları bölümlerde çıkıyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Thin lines no longer vanish",
                    "Les traits fins ne disparaissent plus",
                    "Las líneas finas ya no desaparecen",
                    "Тонкие линии больше не исчезают",
                    "Dünne Linien verschwinden nicht mehr",
                    "Le linee sottili non spariscono più",
                    "Linhas finas não somem mais",
                    "细线不再消失",
                    "İnce çizgiler artık kaybolmuyor",
                ],
                texts: [
                    "A line thinner than a pixel on screen disappeared or broke into dashes.",
                    "Un trait plus fin qu'un pixel à l'écran disparaissait ou se cassait en pointillés.",
                    "Una línea más fina que un píxel en pantalla desaparecía o se rompía en trazos.",
                    "Линия тоньше пикселя на экране пропадала или распадалась на штрихи.",
                    "Eine Linie, die auf dem Bildschirm dünner als ein Pixel war, verschwand oder zerfiel in Striche.",
                    "Una linea più sottile di un pixel sullo schermo spariva o si spezzava in trattini.",
                    "Uma linha mais fina que um pixel na tela sumia ou se partia em tracinhos.",
                    "屏幕上细于一个像素的线条以前会消失或断成虚线。",
                    "Ekranda bir pikselden ince bir çizgi kayboluyor ya da kesik kesik görünüyordu.",
                ],
            },
        ],
    },
    Release {
        version: "2.0.2",
        date: "2026-10-21",
        notes: &[
            Note {
                kind: Kind::Added,
                titles: [
                    "The full Happy Wheels",
                    "Happy Wheels complet",
                    "Happy Wheels completo",
                    "Полная версия Happy Wheels",
                    "Das komplette Happy Wheels",
                    "Happy Wheels completo",
                    "Happy Wheels completo",
                    "完整版 Happy Wheels",
                    "Tam Happy Wheels",
                ],
                texts: [
                    "Flashpoint games bigger than 4 GB now download and play.",
                    "Les jeux Flashpoint de plus de 4 Go se téléchargent et se jouent.",
                    "Los juegos de Flashpoint de más de 4 GB ahora se descargan y se juegan.",
                    "Игры Flashpoint больше 4 ГБ теперь скачиваются и запускаются.",
                    "Flashpoint-Spiele über 4 GB lassen sich jetzt laden und spielen.",
                    "I giochi Flashpoint oltre i 4 GB ora si scaricano e si giocano.",
                    "Jogos do Flashpoint com mais de 4 GB agora baixam e rodam.",
                    "超过 4 GB 的 Flashpoint 游戏现在可以下载和游玩。",
                    "4 GB'tan büyük Flashpoint oyunları artık indirilip oynanabiliyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "No save lost from the HOME Menu",
                    "Plus de sauvegarde perdue depuis le menu HOME",
                    "Ninguna partida perdida desde el menú HOME",
                    "Сохранения не теряются при выходе через HOME",
                    "Kein Spielstand geht im HOME-Menü verloren",
                    "Nessun salvataggio perso dal menu HOME",
                    "Nenhum save perdido pelo menu HOME",
                    "从 HOME 菜单关闭不再丢失存档",
                    "HOME menüsünden kapatınca kayıt kaybolmuyor",
                ],
                texts: [
                    "Closing FlashNX from the HOME Menu no longer loses a game's last save.",
                    "Fermer FlashNX depuis le menu HOME ne perd plus la dernière sauvegarde d'un jeu.",
                    "Cerrar FlashNX desde el menú HOME ya no pierde la última partida guardada de un juego.",
                    "Закрытие FlashNX из меню HOME больше не теряет последнее сохранение игры.",
                    "FlashNX über das HOME-Menü zu schließen, verliert nicht mehr den letzten Spielstand eines Spiels.",
                    "Chiudere FlashNX dal menu HOME non perde più l'ultimo salvataggio di un gioco.",
                    "Fechar o FlashNX pelo menu HOME não perde mais o último save de um jogo.",
                    "从 HOME 菜单关闭 FlashNX 时，不会再丢失游戏的最新存档。",
                    "FlashNX'i HOME menüsünden kapatmak artık bir oyunun son kaydını kaybettirmiyor.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Puffle Launch, Pufflescape, Raze 2",
                    "Puffle Launch, Pufflescape, Raze 2",
                    "Puffle Launch, Pufflescape, Raze 2",
                    "Puffle Launch, Pufflescape, Raze 2",
                    "Puffle Launch, Pufflescape, Raze 2",
                    "Puffle Launch, Pufflescape, Raze 2",
                    "Puffle Launch, Pufflescape, Raze 2",
                    "Puffle Launch、Pufflescape、Raze 2",
                    "Puffle Launch, Pufflescape, Raze 2",
                ],
                texts: [
                    "Puffle Launch keeps its progress, Pufflescape its scores, and Raze 2 gets past its loading screen.",
                    "Puffle Launch garde sa progression, Pufflescape ses scores, et Raze 2 passe son écran de chargement.",
                    "Puffle Launch guarda su progreso, Pufflescape sus puntuaciones y Raze 2 pasa su pantalla de carga.",
                    "Puffle Launch сохраняет прогресс, Pufflescape сохраняет рекорды, а Raze 2 проходит экран загрузки.",
                    "Puffle Launch behält den Fortschritt, Pufflescape die Punktestände, und Raze 2 kommt über den Ladebildschirm hinaus.",
                    "Puffle Launch conserva i progressi, Pufflescape i punteggi, e Raze 2 supera la schermata di caricamento.",
                    "Puffle Launch guarda o progresso, Pufflescape as pontuações, e Raze 2 passa da tela de carregamento.",
                    "Puffle Launch 会保存进度，Pufflescape 会保存分数，Raze 2 能越过加载画面。",
                    "Puffle Launch ilerlemesini, Pufflescape skorlarını saklıyor; Raze 2 de yükleme ekranını geçiyor.",
                ],
            },
        ],
    },
    Release {
        version: "2.0.1",
        date: "2026-10-18",
        notes: &[
            Note {
                kind: Kind::Added,
                titles: [
                    "FlashNX updates itself",
                    "FlashNX se met à jour",
                    "FlashNX se actualiza solo",
                    "FlashNX обновляется сам",
                    "FlashNX aktualisiert sich selbst",
                    "FlashNX si aggiorna da solo",
                    "O FlashNX se atualiza sozinho",
                    "FlashNX 可以自动更新",
                    "FlashNX kendini güncelliyor",
                ],
                texts: [
                    "When a newer version is out, FlashNX offers it once and installs it only if you accept. Settings > About checks again.",
                    "Quand une nouvelle version sort, FlashNX la propose une fois et ne l'installe que si tu acceptes. Réglages > À propos vérifie de nouveau.",
                    "Cuando sale una versión nueva, FlashNX la ofrece una vez y solo la instala si aceptas. Ajustes > Acerca de vuelve a comprobarlo.",
                    "Когда выходит новая версия, FlashNX один раз предлагает её и устанавливает только с вашего согласия. Проверить снова можно в Настройки > О программе.",
                    "Erscheint eine neue Version, bietet FlashNX sie einmal an und installiert sie nur, wenn du zustimmst. Einstellungen > Info prüft erneut.",
                    "Quando esce una nuova versione, FlashNX la propone una volta e la installa solo se accetti. Impostazioni > Informazioni controlla di nuovo.",
                    "Quando sai uma versão nova, o FlashNX a oferece uma vez e só instala se você aceitar. Ajustes > Sobre verifica de novo.",
                    "有新版本时，FlashNX 会提示一次，只有你同意才会安装。可在 设置 > 关于 中再次检查。",
                    "Yeni bir sürüm çıktığında FlashNX bunu bir kez önerir ve yalnızca kabul edersen kurar. Ayarlar > Hakkında yeniden denetler.",
                ],
            },
            Note {
                kind: Kind::Fixed,
                titles: [
                    "Downloads that do not fit",
                    "Les téléchargements trop gros",
                    "Descargas que no caben",
                    "Загрузки, которые не помещаются",
                    "Downloads, die nicht passen",
                    "Download che non entrano",
                    "Downloads que não cabem",
                    "放不下的下载",
                    "Sığmayan indirmeler",
                ],
                texts: [
                    "A download too big for the SD card stops at once and says how much room to free.",
                    "Un téléchargement trop gros pour la carte SD s'arrête tout de suite et dit combien de place libérer.",
                    "Una descarga demasiado grande para la tarjeta SD se detiene enseguida y dice cuánto espacio liberar.",
                    "Загрузка, слишком большая для SD-карты, сразу останавливается и сообщает, сколько места освободить.",
                    "Ein Download, der zu groß für die SD-Karte ist, stoppt sofort und sagt, wie viel Platz frei werden muss.",
                    "Un download troppo grande per la scheda SD si ferma subito e dice quanto spazio liberare.",
                    "Um download grande demais para o cartão SD para na hora e diz quanto espaço liberar.",
                    "下载内容超出 SD 卡容量时会立即停止，并告诉你需要释放多少空间。",
                    "SD kart için fazla büyük bir indirme hemen durur ve ne kadar yer açılması gerektiğini söyler.",
                ],
            },
        ],
    },
    Release {
        version: "2.0.0",
        date: "2026-10-16",
        notes: &[
            Note {
                kind: Kind::Changed,
                titles: [
                    "A new interface",
                    "Une nouvelle interface",
                    "Una interfaz nueva",
                    "Новый интерфейс",
                    "Eine neue Oberfläche",
                    "Una nuova interfaccia",
                    "Uma nova interface",
                    "全新界面",
                    "Yeni bir arayüz",
                ],
                texts: [
                    "The console's fonts and button glyphs, icons, covers of every shape, and sounds. Play shows your folders under the tabs.",
                    "Les polices et les boutons de la console, des icônes, des jaquettes de toutes formes et des sons. Jouer montre tes dossiers sous les onglets.",
                    "Las fuentes y los botones de la consola, iconos, portadas de todas las formas y sonidos. Jugar muestra tus carpetas bajo las pestañas.",
                    "Шрифты и значки кнопок консоли, иконки, обложки любой формы и звуки. Во вкладке «Играть» видны ваши папки.",
                    "Die Schriften und Tastensymbole der Konsole, Icons, Cover in jeder Form und Töne. Spielen zeigt deine Ordner unter den Tabs.",
                    "I caratteri e i tasti della console, icone, copertine di ogni forma e suoni. Gioca mostra le tue cartelle sotto le schede.",
                    "As fontes e os botões do console, ícones, capas de todos os formatos e sons. Jogar mostra suas pastas abaixo das abas.",
                    "使用主机的字体和按键图标，加入图标、各种形状的封面和音效。“游戏”页在标签下方显示你的文件夹。",
                    "Konsolun yazı tipleri ve tuş simgeleri, ikonlar, her biçimde kapaklar ve sesler. Oyna, klasörlerini sekmelerin altında gösterir.",
                ],
            },
            Note {
                kind: Kind::Changed,
                titles: [
                    "Options, pause and settings in panels",
                    "Options, pause et réglages en panneaux",
                    "Opciones, pausa y ajustes en paneles",
                    "Параметры, пауза и настройки в панелях",
                    "Optionen, Pause und Einstellungen als Leisten",
                    "Opzioni, pausa e impostazioni in pannelli",
                    "Opções, pausa e ajustes em painéis",
                    "选项、暂停和设置改为面板",
                    "Seçenekler, duraklatma ve ayarlar panellerde",
                ],
                texts: [
                    "A game's options open on the right with its cover, the pause menu down the left over the game, and Settings is laid out like the console's.",
                    "Les options d'un jeu s'ouvrent à droite avec sa jaquette, le menu pause à gauche par-dessus le jeu, et Réglages est rangé comme sur la console.",
                    "Las opciones de un juego se abren a la derecha con su portada, el menú de pausa a la izquierda sobre el juego, y Ajustes se organiza como en la consola.",
                    "Параметры игры открываются справа вместе с обложкой, меню паузы слева поверх игры, а Настройки устроены как в консоли.",
                    "Die Optionen eines Spiels öffnen sich rechts mit seinem Cover, das Pausenmenü links über dem Spiel, und die Einstellungen sind wie die der Konsole aufgebaut.",
                    "Le opzioni di un gioco si aprono a destra con la copertina, il menu di pausa a sinistra sopra il gioco, e Impostazioni è organizzato come quello della console.",
                    "As opções de um jogo abrem à direita com a capa, o menu de pausa à esquerda sobre o jogo, e Ajustes é organizado como o do console.",
                    "游戏选项在右侧打开并显示封面，暂停菜单在左侧覆盖游戏，设置页的布局和主机一样。",
                    "Bir oyunun seçenekleri kapağıyla sağda, duraklatma menüsü oyunun üstünde solda açılır; Ayarlar da konsoldaki gibi düzenlendi.",
                ],
            },
            Note {
                kind: Kind::Added,
                titles: [
                    "Shelves in Import",
                    "Des étagères dans Importer",
                    "Estantes en Importar",
                    "Полки во вкладке «Загрузка»",
                    "Regale im Import",
                    "Scaffali in Importa",
                    "Prateleiras em Importar",
                    "“导入”中的货架",
                    "Aktar'da raflar",
                ],
                texts: [
                    "Import opens on Flashpoint games picked at random, and on a studio drawn from the whole archive.",
                    "Importer s'ouvre sur des jeux Flashpoint tirés au hasard et sur un studio tiré dans toute l'archive.",
                    "Importar se abre con juegos de Flashpoint elegidos al azar y un estudio sacado de todo el archivo.",
                    "«Загрузка» открывается со случайными играми Flashpoint и студией, выбранной из всего архива.",
                    "Import öffnet mit zufällig gewählten Flashpoint-Spielen und einem Studio aus dem ganzen Archiv.",
                    "Importa si apre su giochi Flashpoint scelti a caso e su uno studio estratto da tutto l'archivio.",
                    "Importar abre com jogos do Flashpoint sorteados e um estúdio sorteado de todo o acervo.",
                    "“导入”页会显示随机挑选的 Flashpoint 游戏，以及从整个档案中随机抽取的工作室。",
                    "Aktar, rastgele seçilen Flashpoint oyunları ve tüm arşivden çekilen bir stüdyoyla açılır.",
                ],
            },
            Note {
                kind: Kind::Added,
                titles: [
                    "Up to four players",
                    "Jusqu'à quatre joueurs",
                    "Hasta cuatro jugadores",
                    "До четырёх игроков",
                    "Bis zu vier Spieler",
                    "Fino a quattro giocatori",
                    "Até quatro jogadores",
                    "最多四名玩家",
                    "Dört oyuncuya kadar",
                ],
                texts: [
                    "Each with a controller of their own, and a single Joy-Con held on its side counts as a whole controller.",
                    "Chacun avec sa manette, et un Joy-Con seul tenu à l'horizontale compte comme une manette entière.",
                    "Cada uno con su mando, y un Joy-Con solo en horizontal cuenta como un mando entero.",
                    "У каждого свой контроллер, а один Joy-Con, повёрнутый горизонтально, считается полноценным контроллером.",
                    "Jeder mit eigenem Controller, und ein einzelner, quer gehaltener Joy-Con zählt als ganzer Controller.",
                    "Ognuno col proprio controller, e un solo Joy-Con tenuto in orizzontale vale come un controller intero.",
                    "Cada um com seu controle, e um Joy-Con sozinho na horizontal conta como um controle inteiro.",
                    "每人一个手柄，单独横握的一只 Joy-Con 也算作一个完整手柄。",
                    "Herkesin kendi kumandası olur; yatay tutulan tek bir Joy-Con da tam bir kumanda sayılır.",
                ],
            },
            Note {
                kind: Kind::Added,
                titles: [
                    "A game as its own app",
                    "Un jeu en appli à part",
                    "Un juego como app propia",
                    "Игра как отдельное приложение",
                    "Ein Spiel als eigene App",
                    "Un gioco come app a sé",
                    "Um jogo como app próprio",
                    "把游戏做成独立应用",
                    "Kendi uygulaması olan bir oyun",
                ],
                texts: [
                    "A tool attached to the release, run on a computer, turns a game into a Switch app that starts straight into it.",
                    "Un outil joint à la version, lancé sur un ordinateur, fait d'un jeu une appli Switch qui démarre directement dessus.",
                    "Una herramienta adjunta a la versión, usada en un ordenador, convierte un juego en una app de Switch que arranca directamente en él.",
                    "Инструмент, приложенный к релизу и запускаемый на компьютере, превращает игру в приложение Switch, которое сразу её открывает.",
                    "Ein dem Release beigelegtes Werkzeug macht am Computer aus einem Spiel eine Switch-App, die direkt darin startet.",
                    "Uno strumento allegato alla versione, usato su un computer, trasforma un gioco in un'app Switch che parte direttamente nel gioco.",
                    "Uma ferramenta anexada à versão, usada no computador, transforma um jogo num app de Switch que abre direto nele.",
                    "随版本附带的工具可在电脑上运行，把一个游戏做成直接启动该游戏的 Switch 应用。",
                    "Sürüme eklenen ve bilgisayarda çalıştırılan bir araç, bir oyunu doğrudan onu açan bir Switch uygulamasına dönüştürür.",
                ],
            },
        ],
    },
];

/// The version whose notes were opened last (`SEEN_FILE`), read once.
static SEEN: Mutex<Option<std::string::String>> = Mutex::new(None);

fn seen() -> std::string::String {
    let Ok(mut g) = SEEN.lock() else { return std::string::String::new() };
    if let Some(v) = g.as_ref() {
        return v.clone();
    }
    let v = crate::sources::gamezip::read_file_bounded(SEEN_FILE, 256)
        .map(|b| std::string::String::from_utf8_lossy(&b).trim().to_string())
        .unwrap_or_default();
    *g = Some(v.clone());
    v
}

/// This version's notes not opened yet: the gold dot on the Réglages tab and
/// on the section. Only for a version that has notes here.
pub(crate) fn unseen() -> bool {
    let here = crate::bugreport::APP_VERSION;
    RELEASES.iter().any(|r| numbers(r.version) == numbers(here)) && seen() != here
}

/// The page was opened: no dot until the next version.
pub(crate) fn mark_seen() {
    if !unseen() {
        return;
    }
    if let Ok(mut g) = SEEN.lock() {
        *g = Some(crate::bugreport::APP_VERSION.to_string());
    }
    if std::fs::write(SEEN_FILE, crate::bugreport::APP_VERSION).is_ok() {
        crate::sd::commit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_whole() {
        for r in RELEASES {
            assert!(!r.notes.is_empty(), "{}", r.version);
            for n in r.notes {
                for s in n.titles.iter().chain(n.texts.iter()) {
                    assert!(!s.trim().is_empty(), "{}: empty note", r.version);
                    assert!(!s.contains('\u{2014}') && !s.contains('\u{2013}'), "{}: dash in {}", r.version, s);
                }
            }
        }
        // Newest first.
        for w in RELEASES.windows(2) {
            assert!(numbers(w[0].version) > numbers(w[1].version));
        }
    }
}
