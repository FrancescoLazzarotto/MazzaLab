# Guida di MazzaLab

*[Read in English](README.md)*

Per il direttore di scena, l'operatore audio e luci e il tecnico che prepara
lo show. Descrive quello che il programma fa oggi; ciò che è ancora nel piano
di lavoro non è descritto. Per la parte tecnica: [API dei client](../protocols/client-api.md),
[dizionario OSC](../protocols/osc.md) e [piano](../PIANO.md).

Prima volta? Il [tutorial](tutorial.it.md) costruisce un primo atto passo per passo. Pulsanti, uno Stream Deck o un
controller MIDI: [superfici di controllo](control-surfaces.it.md).

## Indice

1. [Installare e avviare](#1-installare-e-avviare)
2. [Il file dello show e la cartella media](#2-il-file-dello-show-e-la-cartella-media)
3. [Lo schermo](#3-lo-schermo)
4. [La cue list e i tipi di cue](#4-la-cue-list-e-i-tipi-di-cue)
5. [L'inspector](#5-linspector)
6. [GO, standby e trasporto](#6-go-standby-e-trasporto)
7. [Cart](#7-cart)
8. [Audio](#8-audio)
9. [Luci](#9-luci)
10. [Video e stage](#10-video-e-stage)
11. [Trigger: tasti, MIDI, OSC, timecode, orario](#11-trigger)
12. [Cue di rete e MIDI, timecode in uscita](#12-cue-di-rete-e-midi-timecode-in-uscita)
13. [Tablet: vista show, codici](#13-tablet)
14. [Salvare, aprire, copie e recupero](#14-salvare-aprire-copie-e-recupero)
15. [Scorciatoie da tastiera](#15-scorciatoie-da-tastiera)
16. [Aspetto e lingua](#16-aspetto-e-lingua)

## 1. Installare e avviare

MazzaLab funziona su Windows, macOS e Linux. Si avvia in due modi, e in
entrambi lo schermo dell'operatore è lo stesso.

- **L'app desktop** fa girare il server dello show dentro una finestra. Si usa
  sulla macchina che riproduce lo show.
- **Il server senza schermo** (headless) si apre da un browser di qualunque
  macchina della rete. Si usa per una macchina in rack o un media server.

Oggi entrambi si compilano dai sorgenti (il README ha i comandi: servono Rust e
Node.js, e lo schermo web si costruisce una volta con `npm run build`). Gli
installer si producono con Tauri; vedi il README.

```
cargo run -p mazzalab-desktop -- il-mio-show.mazzalab
cargo run -p mazzalab-server  -- il-mio-show.mazzalab --ui-dir apps/mazzalab-web/dist
```

Se il file dello show non esiste ancora, viene creato al primo salvataggio.

Il server ascolta sulla porta **53080** (browser, tablet, stage) e **53000**
(OSC). Apri `http://<indirizzo della macchina>:53080` da un browser della stessa
rete per avere lo schermo dell'operatore. Opzioni utili del server headless:

| Opzione | Fa |
| --- | --- |
| `--http-port`, `--osc-port` | cambia le porte |
| `--bind` | l'indirizzo su cui ascoltare (tutti, di default) |
| `--no-audio` | parte senza aprire un dispositivo audio |
| `--recover` | apre l'autosave se è più recente del file (vedi [sezione 14](#14-salvare-aprire-copie-e-recupero)) |
| `--passcode-local` | chiede i codici anche sulla macchina stessa |

Lo schermo si può anche installare come app dal browser (tiene i propri file, e
si ricarica anche se la rete cade per un attimo; lo show invece ha bisogno del
server).

## 2. Il file dello show e la cartella media

Uno show è un solo file con estensione `.mazzalab`. È testo (JSON), quindi si
può tenere sotto controllo di versione e confrontare. Contiene le cue list, le
cue e le impostazioni dello show: dispositivo audio, patch di rete e MIDI,
uscite DMX, fixture, stage, codici.

I media (file audio e video) stanno in una cartella chiamata `media` **accanto al
file dello show**. I cue nominano i file relativi allo show
(`media/Pioggia.wav`), quindi la cartella dello show si copia su un'altra
macchina così com'è.

Per portare dentro dei file:

- trascina file audio sulla cue list (ognuno diventa un cue Audio);
- nel pannello **Media** (a destra) premi il pulsante per aggiungere e scegli i
  file. Funziona anche da tablet, e si possono scegliere più file insieme;
- copiali tu nella cartella `media`.

Il pannello Media elenca il contenuto della cartella, con la dimensione e
quanti cue usano ogni file. **Non usati** nel filtro mostra i file che nessun
cue riproduce. Trascina un file dal pannello sulla cue list per creare un cue
Audio o Video.

Se un file audio o video viene sostituito sul disco mentre lo show è aperto, gli
operatori ricevono un avviso col cue il cui file è cambiato. Un cue Audio rilegge
la sua durata e dimentica la loudness misurata; un cue in riproduzione tiene ciò
che aveva già caricato, quindi riavvialo per sentire il file nuovo.

Uno show non ancora salvato non ha una cartella, quindi non si possono
aggiungere media: salvalo prima.

## 3. Lo schermo

- **Barra in alto**: nome dello show, *Modificato* se ci sono modifiche non
  salvate, il selettore di modalità (**Modifica** / **Show**), annulla e
  ripeti, apri, nuovo, salva con nome, salva, impostazioni.
- **A sinistra**: il trasporto (GO, standby, pulsanti), la toolbox con i tipi
  di cue, le schede delle cue list, la cue list e sotto l'inspector.
- **A destra**: uscita audio con meter e livello master, luci, il monitor degli
  stage (se lo show ha cue Video o Text), i cue attivi e i media.
- **Riga in basso**: numero di cue, timecode in ingresso, il dispositivo audio,
  la connessione e, se lo show chiede un codice, cosa permette il tuo.

La **modalità Show** blocca le modifiche: nessun tasto premuto per sbaglio può
cambiare lo show. Usala per la recita. La scelta vale per ogni dispositivo.

Il pulsante a due colonne, a destra delle schede, mostra due cue list
affiancate. Clicca in un pannello per lavorarci; le schede cambiano allora la
lista di quel pannello. GO e inspector seguono l'ultimo pannello in cui hai
lavorato. L'affiancamento vale per dispositivo.

## 4. La cue list e i tipi di cue

Uno show ha una o più cue list. Ogni riga è un cue: numero, nome, target (il
file, il messaggio o il cue a cui punta), pre-wait, durata dell'azione,
post-wait, un segno per auto-continue o auto-follow, e un flag o un'avvertenza.
Un numero colorato indica un'etichetta di colore. Il segno di avvertenza dice
che il cue non può ancora fare nulla (manca il file, il target, il messaggio...).

Aggiungi i cue dalla toolbox sopra la lista; il nuovo va dopo quello
selezionato. Doppio clic su un numero o un nome per modificarlo. Trascina le
righe per spostarle; trascina un cue su un Group per metterlo dentro. Copia,
taglia, incolla e duplica funzionano come al solito (vedi la
[sezione 15](#15-scorciatoie-da-tastiera)). **Group** raggruppa i cue
selezionate. **Rinumera** numera la selezione da un primo numero con un passo.

**Ricerca**: il campo sopra la lista cerca nel numero, nel nome e nelle note;
i menu restringono per tipo di cue e colore e il pulsante flag mostra solo le
cue con il flag. **Ctrl+F** porta al campo, **Esc** lo svuota. Il filtro nasconde
solo le righe: GO e standby seguono la lista vera.

**Cue list**: le schede sopra la lista. Il più ne aggiunge una, il pulsante cart
aggiunge un cart ([sezione 7](#7-cart)), doppio clic su una scheda per
rinominarla, il cestino elimina quella aperta. I pulsanti a destra esportano la
lista in CSV, ne importano una, e stampano il foglio dei cue (la finestra di
stampa del browser può salvarlo in PDF). L'importazione legge un CSV dai nomi
delle colonne, in inglese o in italiano; le colonne che non conosce sono
ignorate e il tipo di default è Memo.

### Tipi di cue

| Tipo | Fa |
| --- | --- |
| **Audio** | riproduce un file sonoro: tagli, loop, slice, fade, livello, instradamento |
| **Video** | riproduce un file video su uno stage |
| **Text** | mostra un testo su uno stage |
| **Light** | imposta i livelli DMX con comandi in stile console, con un fade |
| **Fade** | porta al livello voluto (o opacità, o posizione) un altro cue, nel tempo |
| **Network** | manda messaggi OSC o semplici su UDP o TCP |
| **MIDI** | manda un messaggio MIDI: note, controller, program change, SysEx, MIDI Show Control |
| **Timecode** | manda MTC o LTC |
| **Group** | contiene altri cue e li fa partire in uno di cinque modi |
| **Start, Stop, Pause, Load, Reset, Devamp, Go To, Arm, Disarm** | agiscono sul cue indicato come target |
| **Target** | sta al posto di un altro cue, dal suo numero |
| **Wait** | non fa nulla per la sua durata (utile con l'auto-follow) |
| **Memo** | una nota nella lista; non fa nulla |

Un cue **Mic** porta un ingresso dal vivo sulle uscite dello show finché va: scegli l'ingresso e i canali (`1, 2` o `1-4`), un livello, un fade in e, se vuoi, l'instradamento, come per un cue audio. Un cue Camera si può aggiungere ma per ora non fa nulla.

Un cue **Script** esegue uno script [Lua](https://www.lua.org/manual/5.4/) breve quando parte. Lo script chiede allo show di fare delle cose e lo show le fa quando lo script è finito, nell'ordine:

```lua
-- finita l'intro, entra la scena
if mazzalab.running("1") then
  mazzalab.stop("1")
end
mazzalab.start("2")
mazzalab.osc("/cue/3/preWait", 2)      -- qualunque messaggio OSC che lo show capisce
mazzalab.notify("la scena 2 è su")     -- mostrato agli operatori
```

Un cue si indica col numero, l'id o il nome. Le funzioni sono `go()`, `start(cue)`, `stop(cue)`, `pause(cue)`, `resume(cue)`, `load(cue, secondi)`, `stop_all()`, `pause_all()`, `resume_all()`, `panic()` e `osc(indirizzo, …)`; per chiedere `exists(cue)`, `running(cue)`, `paused(cue)`, `armed(cue)`, `name(cue)`, `number(cue)`, `type(cue)` (minuscolo: `audio`, `midi file`…), `phase(cue)` (`pre_wait` o `action` mentre gira), `elapsed(cue)` e `duration(cue)` (secondi), `playhead()` (il numero del cue su cui sta il playhead) e `now()`; per dire qualcosa `log(…)` (anche `print`) e `notify(testo)`. Uno script non raggiunge file, rete, orologio o numeri casuali e non può caricare altro codice, così un backup e un replay lo eseguono allo stesso risultato. Uno script che lavora troppo (circa cinque milioni di istruzioni) o usa troppa memoria viene fermato, e uno script che fallisce non fa niente di ciò che chiedeva: gli operatori ricevono un avviso che nomina la riga. Il controllo preliminare segnala uno script vuoto, un linguaggio sbagliato e un errore di sintassi.

I **Group** fanno partire i figli in uno di cinque modi: *Timeline (avvia
tutti)* avvia tutti i figli insieme, ognuno ritardato dal proprio pre-wait;
*Avvia il primo*, *Avvia il primo ed entra*, *Avvia a caso* e *Playlist* fanno
quello che dicono.

**Tempi.** Ogni cue ha un *pre-wait* (un ritardo prima dell'azione) e un
*post-wait*. *Continua* sceglie cosa succede dopo: **Non continuare** aspetta il
GO successivo; **Auto-continue** avvia il cue seguente quando è passato il
post-wait, contato da quando parte l'azione di questo cue; **Auto-follow** avvia
il seguente appena finisce l'azione di questo. Un cue disarmato viene saltato;
*Armata* è nella scheda Generale.

## 5. L'inspector

Seleziona un cue e l'inspector mostra le sue schede. Più cue selezionati si
modificano insieme per i campi che hanno in comune.

- **Generale** (tutti i cue): numero, colore, nome, target (per i cue che
  puntano a un'altra), pre-wait, post-wait, modo di continuazione, armata, flag
  e note.
- **Tempi e loop** (Audio): il file e la sua forma d'onda; inizio e fine; loop e
  slice. Vedi la [sezione 8](#8-audio).
- **Livelli** (Audio): livello, fade in e out, matrice di instradamento, patch
  di uscita.
- **La scheda propria del cue** (col nome del tipo: Wait, Fade, Network, MIDI,
  Light, Timecode, Group...): cosa fa il cue.
- **Geometria** (Video, Text): dove sta l'immagine o il testo sul suo stage.
- **Trigger** (tutti i cue): cosa lo avvia dall'esterno. Vedi la
  [sezione 11](#11-trigger).

In un Group in modalità timeline la scheda disegna anche i figli come barre su
una scala dei tempi: trascina una barra per cambiare il pre-wait di quel figlio
(da tastiera, le frecce sinistra e destra spostano una barra selezionata di un
decimo di secondo, di un secondo con Shift).

Le modifiche valgono subito e si possono annullare.

## 6. GO, standby e trasporto

Il cue in **standby** è quello che il GO avvierà. Compare accanto al pulsante GO
con numero, nome e note. Dopo che un cue parte, lo standby passa al cue
successiva della lista.

- **GO** (Spazio) avvia il cue in standby. La **protezione doppio GO** nelle
  impostazioni ignora un secondo GO che arriva troppo presto dopo il primo.
- Selezionare un cue lo mette in standby; si disattiva in Impostazioni,
  *Questo dispositivo*, su un secondo schermo che non deve spostarlo. **Invio**
  mette in standby il cue selezionato; lo fa anche il doppio clic sul margine
  sinistro di una riga.
- **V** avvia il cue selezionato senza spostare lo standby.
- **Stop**, **Pausa** e **Riprendi** agiscono su tutti i cue in corso. **Reset**
  ferma tutto e torna all'inizio della lista.
- **Panic** (Esc) sfuma e ferma tutto, nel *tempo di sfumo del panic* delle
  impostazioni.
- **Cue attive** (pannello a destra) elenca quello che sta andando, con
  avanzamento e tempo residuo, e pausa, ripresa e stop per ognuna; un suono o un
  ingresso mic ha anche una sottile barra del livello sotto l'avanzamento. **Sfuma** su
  un suono o un video lo abbassa nel tempo di sfumo del panic e lo ferma, senza
  toccare lo show: per quando il cue che avrebbe dovuto farlo non esiste.
- **Load**: un clic sulla forma d'onda di un cue audio lo carica a quel punto;
  la partenza successiva riprende da lì. Da tastiera, con Tab si arriva alla forma
  d'onda e le frecce (Maiusc per un decimo di secondo, Ctrl per dieci secondi),
  Home e Fine spostano il punto; `+`, `-` e `0` ingrandiscono, `S` taglia una
  slice nel punto di caricamento.

## 7. Cart

Un **cart** è una cue list mostrata come griglia di pulsanti, per effetti
sonori e altri cue chiamati senza un ordine fisso. Se ne aggiunge uno col
pulsante cart accanto alle schede. Un clic su un pulsante avvia il suo cue (e lo
ferma se è in corso). I cue entrano in un cart come in una lista: trascinando o
rilasciando file, o aggiungendoli dalla toolbox.

## 8. Audio

**Dispositivo.** Impostazioni, *Audio*: scegli il dispositivo di uscita, la
frequenza di campionamento e la dimensione del buffer (buffer piccoli danno meno
latenza e chiedono una macchina più veloce), e il livello master. I driver ASIO
su Windows sono un'opzione della compilazione. Se il dispositivo scelto manca,
lo show suona sull'uscita predefinita e la riga in basso lo dice. Si può
scegliere un secondo dispositivo per il **preascolto**: nell'inspector, il
pulsante delle cuffie riproduce il cue lì, una volta, con tagli e fade, fuori
dallo show.

**Meter.** Ogni canale di uscita ha una barra: la parte piena è il suo RMS, che
dice quanto suona forte, e quella tenue dietro il picco; un segno tiene il picco
recente e una luce mostra il clipping. Sotto le barre, *Loudness* legge il mix in
LUFS sugli ultimi 400 ms circa (la misura pesata K usata in broadcast).

**Effetti.** Impostazioni, *Audio*, *Effetti*: una catena sul mix di tutte le
uscite, nell'ordine mostrato, dopo il livello master. Un **equalizzatore** (fino
a 8 bande: picco, shelf basso e alto, passa alto e passa basso), un
**compressore** (soglia, rapporto, attacco, rilascio, recupero; tutti i canali
scendono insieme), un **limitatore** che guarda avanti circa mezzo millisecondo
così che niente superi il suo tetto, e un'**eco** con feedback. Ognuno si può
escludere, spostare su e giù o togliere. Cambiarne uno lo fa ripartire, quindi la
coda di un'eco si taglia.

Un cue Audio e un cue Mic possono avere **effetti propri**, degli stessi tipi, in
*Effetti* in fondo all'Ispettore. Lavorano sul suono di quel cue prima del suo
livello e del suo instradamento, e si leggono all'avvio del cue: una modifica
arriva a un cue già in corso alla prossima partenza.

**Canali di uscita.** Sotto il livello master, ogni canale del dispositivo ha un
nome, un livello in dB, un muto, un inverti-polarità e un ritardo (fino a 500 ms;
1 ms sono circa 34 cm d'aria, quindi serve ad allineare gli altoparlanti a quelli
più vicini al pubblico). Valgono per tutto ciò che suona, dopo il mix, e i meter
mostrano il risultato. Un canale lasciato com'è non viene salvato nello show.

**File.** Si riproducono WAV, AIFF, FLAC, MP3, AAC, ALAC e Vorbis, e anche l'audio dei video MP4 e MOV. Opus (e altri formati come WMA o AC-3) si riproduce se è disponibile un `ffmpeg` (vedi `docs/release.md`). I cue in
standby sul playhead vengono decodificate prima del GO.

**Tempi e loop.** La forma d'onda mostra il file con i fade integrati. Trascina
le due bandierine in alto per impostare inizio e fine. Sotto il righello, i
quadratini sulla linea del fade impostano le durate di fade in e fade out. Lo
zoom si fa con la rotella o con un pizzico, si scorre con Shift e la rotella (o
con la barra che compare quando è ingrandita), o coi pulsanti di zoom. Un clic
nella parte che suona carica il cue a quel punto. Loop: un numero di
riproduzioni, o loop infinito. La **Velocità** suona il file più veloce o più
lento e, come su un nastro, più acuto o più grave; spunta **Mantieni
l'intonazione** per cambiare solo la velocità (tra un quarto e quattro volte;
costa un po' più di elaborazione, e a velocità molto basse i suoni secchi si
sfumano un po').

**Slice.** Alt-clic sulla forma d'onda per tagliare una slice. Ogni slice ha il
proprio numero di riproduzioni (0 la ripete finché non arriva un devamp); i
marcatori si trascinano. Un cue **Devamp** che punta al cue lascia finire il
giro in corso e passa alla slice successiva senza stacco; nell'ultima slice
chiude il cue.

**Livelli e instradamento.** Il livello è in dB. La *matrice di instradamento*
imposta, per ogni canale del file, il livello verso ogni uscita del
dispositivo, in dB, o silenzio. Senza matrice un file mono va alle uscite 1 e 2 e
ogni altro file va canale per canale. Un cue **Fade** che punta a un cue Audio
ne porta il livello a un valore, in un tempo, con curva lineare o a S, e può
fermare il target alla fine.

**La sala.** Per più di una coppia stereo, di' a MazzaLab dove sono gli
altoparlanti: Impostazioni, *Audio*, *Sala*. Aggiungi un altoparlante per ognuno,
dai il suo posto in metri dal posto dell'ascoltatore (*Lato* verso destra, *Avanti*
verso il palco; oppure trascinalo nel disegno) e l'uscita del dispositivo a cui è
collegato. Poi, nei *Livelli* di un cue Audio, spunta **Metti nella sala** e
trascina il suono dove vuoi: MazzaLab calcola la matrice di instradamento, e la
segue se poi sposti gli altoparlanti. Un file stereo o più largo tiene i suoi
canali *Canali distanziati* l'uno dall'altro. Due modi di dividere il suono: il
**DBAP** lo suona da tutti gli altoparlanti, il più vicino più forte, qualunque sia
la forma della sala; il **VBAP** dai due altoparlanti ai lati, più netto quando
gli altoparlanti stanno attorno al posto. In ogni caso il volume totale resta lo
stesso ovunque sia il suono. Un cue **Fade** che punta al suono può *Spostare il
suono nella sala* in un altro punto nel suo tempo, così che viaggi. Per farlo passare
da più punti, spunta *Muovi lungo un percorso nella sala* e trascina i punti numerati:
il suono parte dal punto 1 e va all'ultimo con passo regolare lungo la linea.

## 9. Luci

MazzaLab comanda le luci in rete con **Art-Net** o **sACN**.

**Uscite DMX** (Impostazioni, *Luci*): una riga per universo. Scegli il
protocollo, l'indirizzo del nodo (vuoto: Art-Net in broadcast e per sACN il
gruppo multicast) e il numero di universo sul cavo. Per un'interfaccia USB scegli
*Enttec DMX USB Pro* (vanno bene anche la DMXking ultraDMX e le altre compatibili
con il Pro) e metti come indirizzo la sua porta seriale (`COM3`, `/dev/ttyUSB0`);
non serve il numero di universo. L'Open DMX USB non è supportato.

**Fixture** (Impostazioni, *Fixture*): dai un nome a ogni fixture, indica
universo e primo indirizzo, e di' cosa fanno i suoi canali in ordine
(intensity, red, green, blue...). **Importa file fixture** legge il file `.json`
di una fixture della [Open Fixture Library](https://open-fixture-library.org)
(scegli la modalità se ce n'è più d'una) e la patcha al primo indirizzo libero,
con i canali già nominati (`intensity`, `red`, `pan`, `pan fine`...). Legge allo
stesso modo un file **GDTF** (`.gdtf`), le cui modalità DMX sono quelle tra cui
scegliere; una modalità con matrice di pixel viene lasciata fuori, come le
fixture che hanno solo quella. I **gruppi** riuniscono fixture o
altri gruppi sotto un nome.

**Cue Light.** Un comando per riga, `selezione @ valore`:

```
1 thru 10 @ 50
front wash @ full
front wash + back wash @ #ff8000
2/7 @ out
spot.pan @ 25
all @ out
```

Una selezione unisce i termini con `+`: un indirizzo (da 1 a 512, `2/7` per
l'universo 2), un intervallo (`1 thru 10`), `all` per un universo, o il nome di
una fixture o di un gruppo. `nome.parametro` imposta un solo parametro. Il
valore è una percentuale, `full`, `out`, o un colore `#rrggbb`. Una riga può avere un tempo suo, finendo con `fade` e i
secondi (`back @ #ff8000 fade 5`, anche dopo una palette: `front @ $warm fade 2`):
così un cue porta su lentamente alcune luci e subito le altre; `delay` e i
secondi (`@ 50 delay 2 fade 3`) fa aspettare una riga prima di partire. La *durata* della
cue è il tempo del fade. Un cue cambia solo gli slot che nomina, quindi i look
si sommano; fermarla o premere Panic lascia le luci dove sono. Per un blackout
usa `all @ out`. Il pannello DMX a destra mostra il palco visto dall'alto, con ogni fixture
patchata accesa come dice il DMX (trascinala dove sta, in modalità edit), e gli
slot accesi, coi nomi delle fixture, e sotto ha un **programmer**: scrivi una riga (`front wash @ 75`), con un
fade in secondi se vuoi, e premi Invio per vederla subito sulle luci, fuori da
qualsiasi cue e senza cambiare lo show. **Registra nel cue Luce selezionato** (in
modalità edit, con un solo cue Luce selezionato) aggiunge a quel cue le righe che
hai eseguito.

Per accendere una scena solo finché dura, spunta **Mantieni la scena** sul cue.
La scena resta allora un livello a sé finché il cue non viene fermato, e i
livelli si fondono come nelle console luci: per le intensità vince la più alta
(HTP), per colori e posizioni l'ultima (LTP), e anche la scena impostata dai cue
normali conta come un livello. Fermare il cue fa sfumare le sue intensità nella
sua *durata*, toglie subito i colori, e le scene sotto tornano visibili. Un cue
mantenuto dura finché non lo fermi, quindi un gruppo o un follow non lo aspetta.

Le **palette** tengono una scena sotto un nome. In Impostazioni, scheda Fixture,
una palette ha una riga per valore: un valore (`#ff8000`, `50`), che va a quello
che il comando seleziona, oppure `parametro @ valore` (`pan @ 25`), che va a quel
parametro delle fixture selezionate: una palette può quindi tenere un colore o
una posizione. Un comando la usa come valore, `front wash @ $warm` o
`spot @ $stage left` (maiuscole e spazi non contano). Una palette non può usarne
un'altra, e una con un parametro vuole fixture o gruppi, non indirizzi nudi.
Cambiare una palette cambia tutti i cue che la usano, la volta dopo che girano.

Un cue mantenuto può anche muovere la scena con gli **effetti**, uno per riga:
`selezione effect tipo [rate hz] [period secondi] [depth %] [spread %]`, dove il
tipo è `sine`, `ramp`, `square`, `chase`, `random`, `circle` (pan e tilt di una testa mobile che girano in cerchio attorno a dove li tiene la scena, con raggio pari a metà della profondità) o `rainbow` (che porta rosso, verde e blu di ogni fixture RGB in giro per la ruota dei colori, tanto quanto dice la profondità, invece di attenuare). Un effetto non imposta un
livello: moltiplica quello della scena, tra il pieno e `1 - depth`:
`front wash @ full` con `front wash effect sine rate 0.5 depth 40` va su e giù
tra il pieno e il 60%. Ogni fixture della selezione (ogni canale di un
intervallo) è un passo; `spread` mette i passi in ritardo l'uno dall'altro di
quella parte di ciclo, e fa un'onda, mentre `chase` accende un passo alla volta.
Di default: 1 Hz, depth 100 e nessuno spread. Fermare il cue chiude l'effetto
insieme alla scena. Gli effetti vogliono **Mantieni la scena**; il Preflight li
segnala senza.

## 10. Video e stage

Uno **stage** è uno schermo che mostra i cue Video e Text. Qualunque browser
può essere uno stage: apri `http://<indirizzo della macchina>:53080/?stage=Main`
sul computer del proiettore (aggiungi `&monitor` per una copia muta).
Impostazioni, *Video* elenca gli stage per nome e dimensione (1920 per 1080 di
default); se non ce ne sono, ce n'è uno che si chiama Main.

Nell'app desktop uno stage può anche andare **a schermo intero su un display**:
scegli il display di ogni stage in Impostazioni, *Video*, poi usa *Video, Mostra
gli stage sugli schermi* (Ctrl+Maiusc+D). Il monitor degli stage nel pannello a
destra mostra cosa mostrano gli stage.

**Uno stage nativo.** Per un proiettore che non deve dipendere da un browser c'è
`mazzalab-screen`, un piccolo programma che segue lo show in rete, decodifica i
video con [FFmpeg](https://ffmpeg.org/) e li disegna sulla scheda grafica
(Vulkan, Metal o DirectX 12), a schermo intero:

```
mazzalab-screen --server 192.168.1.10:53080 --stage Main --fullscreen
```

Gli serve un `ffmpeg` che parta, nel path o indicato con `--ffmpeg` o con la
variabile `MAZZALAB_FFMPEG`. `--screen NOME` sceglie il display (di default
quello assegnato allo stage in Impostazioni, *Video*), `--passcode` serve per gli
show che lo chiedono, Esc chiude, e `--snapshot immagine.png` scrive un
fotogramma ed esce, utile per controllare uno stage da terminale. Le immagini
sono collocate come nel browser, e i cue Text sono disegnati coi font installati
su quella macchina (il `font` dello stile del cue ne indica uno; se non c'è si
usa quello predefinito). Questo stage non riproduce l'audio dei video: lo fa lo
stage nel browser.

Un cue **Video** riproduce un file su uno stage, su un layer, con opacità,
inizio e fine, velocità e loop. Un cue **Text** mostra un testo con font,
dimensione, colore, allineamento e un riquadro di sfondo facoltativo. La scheda
**Geometria** colloca un cue sul suo stage: modo di adattamento, posizione,
scala, rotazione e ritaglio, con un'anteprima. Un cue **Fade** che punta a un
cue Video o Text può sfumarne l'opacità e portarlo a una nuova geometria.

**Effetti sull'immagine.** Un cue Video può avere degli effetti sull'immagine, uno
dopo l'altro: luminosità, contrasto, saturazione, tinta, scala di grigi, seppia,
inverti (quelli di colore, in percentuale o gradi, come i filtri CSS) e sfocatura
(pixel dello stage). Si aggiungono in fondo alla scheda Video. Lo stage del browser
li mostra tutti; lo stage nativo li applica tutti sulla scheda grafica (la sfocatura è gaussiana e i
bordi dell'immagine sfumano, come in un browser).

**Uscita al proiettore.** Per uno stage nativo, Impostazioni, *Stage*, *Uscita al
proiettore* raddrizza un'immagine proiettata di sbieco (si sposta ogni angolo, in
percentuale dell'uscita), sfuma i bordi dove due proiettori si sovrappongono (una
parte dell'immagine per ogni lato, e il gamma del display perché la sovrapposizione
non si veda come una banda più chiara) e può mostrare una griglia di allineamento al
posto dell'immagine. Sotto *Griglia di deformazione e maschere* una griglia di 5 per
5 punti si trascina (o si sposta con le frecce, Maiusc per passi più grandi) per
piegare l'immagine sopra gli angoli, per uno schermo curvo o una parete non piana;
fino a quattro maschere, ciascuna di 3-8 angoli, oscurano ciò che l'immagine non
deve toccare (un pilastro, una finestra). Lo stage del browser le ignora.

## 11. Trigger

La scheda **Trigger** di un cue imposta cosa lo avvia dall'esterno, oltre al
GO. Un cue ne può avere più d'uno.

- **Hotkey**: un tasto o una combinazione (`Q`, `F5`, `Ctrl+Shift+1`) che avvia
  il cue da qualsiasi schermo dell'operatore. I tasti che lo schermo usa per sé
  non si possono assegnare.
- **MIDI**: una nota, un controller o un program change in arrivo su un
  qualsiasi ingresso MIDI. Premi *Impara* e muovi il controllo per riempirlo. Una
  nota on con velocity 0 vale come note off. In Impostazioni, *MIDI*, lo stesso
  apprendimento lega GO, Ferma tutto, Panic e i pulsanti del playhead ai
  controlli.
- **OSC**: un indirizzo OSC; un messaggio a quell'indirizzo sulla porta OSC dello
  show (UDP o TCP) avvia il cue. `*` e `?` sostituiscono qualsiasi carattere,
  quindi `/scena/*/go` risponde a `/scena/12/go`.
- **Timecode**: avvia il cue quando il timecode in ingresso (MTC su un qualsiasi
  ingresso MIDI, o LTC su un ingresso audio) passa da quel frame. Un salto o un
  locate non avvia nulla, così lo show si può riavvolgere sopra i suoi trigger.
  L'LTC si legge dall'ingresso e dal canale scelti in Impostazioni, *Audio*; il
  frame rate viene riconosciuto dal segnale.
- **Orario**: un orario (`19:30`, o con i secondi) e i giorni della settimana;
  nessuno vale ogni giorno. *Dalla data* e *Fino alla data* (inclusa) lo
  limitano a una serie di repliche o a una stagione. Scatta quando l'orologio della macchina passa
  dall'orario; una macchina in sospensione in quel momento non avvia nulla.
- **All'apertura dello show**: il cue parte una volta quando il server si avvia
  o quando si apre lo show, come se fosse avviato a mano. Serve per ciò che lo
  show vuole dal primo momento (uno stato delle luci, un messaggio a un
  dispositivo). Un backup che segue il principale non lo avvia: prende ciò che
  il principale ha fatto.
- **Alla chiusura del server**: il cue parte quando `mazzalab-server` viene
  fermato con Ctrl+C, che poi aspetta che finisca (fino a `--close-wait`
  secondi, 30 di default) prima di fermarsi. Serve per lasciare le cose come
  devono stare: uno stato delle luci, un messaggio che spegne un proiettore.
  L'app desktop lo esegue quando esci, dopo la domanda sulle modifiche non
  salvate, e aspetta fino a 30 secondi.

**Controllo remoto via OSC.** Il server risponde sulla porta 53000 agli stessi
indirizzi del dizionario OSC pubblico di QLab 5 (`/go`, `/cue/1/start`,
`/cue/selected/name`...), quindi le superfici di controllo pensate per QLab
funzionano. L'elenco di cosa è supportato è nel [documento OSC](../protocols/osc.md).
Anche una riga di testo semplice inviata via TCP alla porta 53535
(`/cue/3/name "Pioggia"`) funziona, per gli strumenti che non parlano OSC.

## 12. Cue di rete e MIDI, timecode in uscita

**Patch di rete** (Impostazioni, *Rete*): nome, host, porta e protocollo: OSC su
UDP, OSC su TCP (framing SLIP), UDP semplice o TCP semplice. Una **cue Network**
indica una patch (o usa la prima) e contiene un messaggio per riga:
`/indirizzo arg arg` per OSC (i numeri interi sono interi, quelli con la
virgola, cioè col punto, sono float, `true` e `false` booleani, il resto una
stringa), oppure il testo stesso per i protocolli semplici (con `\n`, `\r`, `\t`,
`\xHH`).

**Dispositivi noti.** *Aggiungi un dispositivo noto…* nella scheda Rete crea una
patch col protocollo e la porta giusti per un dispositivo della libreria (un
proiettore PJLink, un relè Shelly, un mixer Behringer X32, Resolume Arena, una
consolle ETC Eos, Bitfocus Companion, QLab o un altro MazzaLab); l'indirizzo lo scrivi tu.
Una cue Network su una patch così ha un menu **Comando del dispositivo** che
aggiunge il messaggio del comando, coi valori di default, da modificare. La
libreria è un insieme di file JSON in un formato aperto e versionato
([descrizioni dei dispositivi](../protocols/devices.md)): copiane uno per
descrivere un altro dispositivo, e mettilo in una cartella `devices` accanto al
file dello show per averlo nei menu.

**Plugin.** Una cartella in `plugins` accanto al file dello show può aggiungere un
pannello alla barra laterale e descrizioni di dispositivi a quei menu
([plugin](../protocols/plugins.md)). I file di un plugin sono controllati con gli
hash del suo manifesto: uno modificato non si carica (compare tra i problemi nella
barra laterale). Un pannello gira in una sandbox e può leggere lo show; solo un
plugin firmato con una chiave elencata in `plugins/trusted-keys.txt` può premere
pulsanti al posto tuo. `mazzalab plugin keygen`, `seal` e `check` li creano e
verificano.

**Rapporti di arresto.** Se MazzaLab si ferma per un guasto, lascia un rapporto di
testo in una cartella `crashes` accanto allo show (versione, sistema, dove si è
fermato e lo stack; niente dello show) e te lo dice alla connessione successiva.
Impostazioni, *Generale* li elenca per scaricarli o cancellarli. Non viene mai
inviato nulla al posto tuo: per far guardare un guasto, manda tu il rapporto.

**Patch MIDI** (Impostazioni, *MIDI*): un nome e una delle porte di uscita della
macchina del server. Una **cue MIDI** manda una nota on o off, un controller, un
program change, byte SysEx, o MIDI Show Control (device, formato del comando,
comando, numero e lista del cue).

Un cue **MIDI File** suona un file MIDI standard (formato 0 o 1, anche con cambi
di tempo) su una patch MIDI, alla velocità che scegli. La sua durata è quella del
file, letta dal server; la pausa lo ferma con le note spente, lo stop spegne le
note, e un cue caricato a un punto parte da lì, con i programmi e i controller
impostati prima. Il file si carica dal cue, come per l'audio.

Le **cue Timecode** mandano timecode da un valore iniziale per una durata (o
finché non le fermi) a un frame rate (24, 25, 30 e varianti drop frame). L'**MTC**
va a una patch MIDI; l'**LTC** esce da un'uscita numerata del dispositivo audio.
La pausa lo ferma; riprendendo, riparte.

## 13. Tablet

Qualunque tablet o telefono in rete è un telecomando: apri
`http://<indirizzo della macchina>:53080`. Non serve installare nulla.

**La vista show.** `http://<indirizzo della macchina>:53080/?view=show` è uno
schermo solo per condurre lo show: il cue in standby con le sue note, un GO
molto grande, standby precedente e successivo, cosa sta andando con il suo
avanzamento, Stop e Panic. Non si modifica nulla.

**Codici.** Uno show senza codici è aperto a chiunque sia in rete. In
Impostazioni, *Codici*, aggiungi dei codici e spunta cosa permette ciascuno:

- **Vista**: vedere lo show e il suo stato;
- **Controllo**: condurlo (GO, stop, pausa, playhead, panic);
- **Modifica**: cambiarlo, salvare, aprire e creare show (Controllo e Modifica
  comprendono la Vista).

Appena esiste il primo codice, ogni altra macchina deve inserirne uno per
entrare; la macchina che fa girare il server non lo chiede mai. Se nessun codice
può modificare, solo quella macchina può cambiare lo show. Un dispositivo che ha
solo Controllo resta in modalità Show e non può cambiare lo show; uno che ha solo
Vista non può nemmeno condurlo. La riga in basso mostra cosa permette il
dispositivo e permette di cambiare codice. Un link può portare il codice:
`...?view=show&passcode=1234`.

**Lavorare insieme.** Chi è connesso compare come un cerchio con le iniziali
nella barra in alto (il nome si imposta in Impostazioni, *Il tuo nome*; prima è
*Guest N*); una matita su un cue dice che qualcun altro lo ha aperto
nell'ispettore. È una cortesia, perché due persone non rifacciano lo stesso cue
per sbaglio: niente viene rifiutato, e vale l'ultima modifica. Per lo show intero c'è un blocco
vero: il lucchetto nella barra in alto blocca lo show contro le modifiche di tutti
(una modalità show più forte, che protegge uno schermo solo). Finché è bloccato
nessuno può modificare né salvare, ma tutti possono condurre lo show; chiunque
potesse modificare può sbloccarlo, e finisce quando il server riparte. Si può bloccare anche un singolo cue, col
lucchetto in cima all'ispettore: nessuno può modificarlo, spostarlo, rinumerarlo
o eliminarlo (né, per un gruppo, togliere cue o metterne) finché non è sbloccato, e
vale comunque per la conduzione. Il blocco si salva con lo show.

I media si possono aggiungere da un tablet nel pannello Media (se il suo codice
può modificare).

## 14. Salvare, aprire, copie e recupero

- **Apri recenti** (app desktop, menu File) elenca gli ultimi dieci show, chiunque
  li abbia aperti; uno sparito dal disco viene tolto dall'elenco quando lo provi.
  *Svuota il menu* azzera l'elenco.
- **Salva** (Ctrl+S) scrive il file dello show. Prima ne viene tenuta una copia
  com'era: accanto al file dello show, la cartella `backups` contiene
  `NOME.1.mazzalab` … `NOME.10.mazzalab`, le versioni sostituite dagli ultimi dieci
  salvataggi, la 1 è la più recente.
- **Autosave**: pochi secondi dopo ogni modifica una copia non salvata viene
  scritta in `backups/NOME.autosave.mazzalab` e tolta al salvataggio. Se il
  programma si ferma prima che tu salvi, riaprendo lo show viene proposta quella
  copia: l'app desktop la apre e segna lo show come *recuperato*; il server
  headless lo fa con `--recover`. Salva per farla diventare lo show.
- **Apri**, **Nuovo** e **Salva con nome** sono nella barra in alto (in modifica)
  e, nell'app desktop, nel menu File (Ctrl+O, Ctrl+N, Ctrl+Maiusc+S). Il selettore
  sfoglia le cartelle della macchina che fa girare il server. Se lo show aperto ha
  modifiche non salvate ti viene chiesto se salvarle, scartarle o annullare.
- **Annulla** e **ripeti** valgono per ogni modifica.

### Backup caldo

Una seconda macchina può condurre lo show insieme alla prima e subentrare se la
prima tace. Il backup parte dallo show della macchina principale e scarica da
solo i suoi media, in rete, in una cartella propria (accanto al suo file come
`media-from-main`, oppure `--follow-media <cartella>`). Si scaricano solo i
percorsi dentro la cartella dello show: se qualche media sta altrove, esegui
prima Consolida sulla macchina principale.

1. Sulla macchina principale non cambia niente: va come sempre.
2. Sul backup avvia il server headless su una copia dello show con `--follow` e
   l'indirizzo della macchina principale:

   ```
   mazzalab-server il-mio-show.mazzalab --ui-dir apps/mazzalab-web/dist --follow http://macchina-principale:53080
   ```

   (aggiungi `?passcode=1234` all'indirizzo se la macchina principale chiede un
   codice).
   Nell'app desktop usa **Server > Segui un altro server come backup…**,
   scrivi l'indirizzo della macchina principale e premi Segui. **Server >
   Subentra al server principale** fa condurre lo show a questa macchina senza
   aspettare.
3. Apri l'indirizzo del backup in un browser. Una riga sotto la barra in alto dice
   che è un backup che segue il server principale, e lo schermo è in sola
   lettura. Rispecchia quello che fa la macchina principale, input per input.
4. Se la macchina principale non risponde per un secondo, il backup subentra:
   manda un avviso (ha preso il controllo), la riga sparisce e lo si può
   comandare. Da quel momento girano i suoi trigger e le sue uscite.

Conosci i limiti: un backup che entra in uno show già avviato fa partire suoni,
video e testi da dove sono, ma non i cue in pausa né quello che gli altri cue
hanno mandato fuori (MIDI, rete, luci); il backup non registra il registro degli
input finché non subentra; e un media aggiunto sulla macchina principale arriva
sul backup qualche secondo dopo la modifica. Provalo prima della replica.

**Show in git.** Uno show è un file di testo, quindi può stare in un repository
git. `mazzalab diff a.mazzalab b.mazzalab` elenca cosa differisce (cue aggiunti,
tolti, spostati o cambiati, per id; `--json` per una macchina), e
`mazzalab merge base ours theirs --output unito.mazzalab` unisce due versioni
nate dalla stessa `base`: ciò che ha cambiato un solo lato viene preso, i cue
aggiunti o modificati in punti diversi si fondono, e ciò che entrambi hanno
cambiato in modo diverso è elencato come conflitto (resta il nostro lato; il
codice di uscita è 1). Come merge driver di git, in `.gitattributes`
`*.mazzalab merge=mazzalab` e nella configurazione di git
`[merge "mazzalab"] driver = mazzalab merge %O %A %B --output %A`.

## 15. Scorciatoie da tastiera

| Tasti | Fa |
| --- | --- |
| Spazio | GO |
| Esc | Panic |
| ↑ ↓ | seleziona il cue precedente o successivo |
| Maiusc + ↑ ↓ | estende la selezione |
| Invio | mette in standby il cue selezionato |
| V | avvia il cue selezionato |
| Ctrl+A | seleziona tutto |
| Ctrl+C, X, V | copia, taglia, incolla |
| Ctrl+D | duplica |
| Ctrl+G | raggruppa |
| Canc | elimina |
| Ctrl+Z, Ctrl+Maiusc+Z | annulla, ripeti |
| Ctrl+S | salva |
| Ctrl+F | cerca nella cue list |

(Su macOS leggi Cmd al posto di Ctrl.) I tasti del trasporto si cambiano per ogni
dispositivo: Impostazioni, *Generale*, *Questo dispositivo*, *Tasti del
trasporto*. Oltre a GO e Panic, si possono dare tasti a Ferma tutto, Pausa,
Riprendi e standby successivo e precedente; un tasto già usato da un'altra
azione, da un cue o dallo schermo viene rifiutato, e *Ripristina i predefiniti*
rimette gli originali. L'hotkey di un cue (scheda Trigger) ha la precedenza.

## 16. Aspetto e lingua

In Impostazioni, *Generale*, *Questo dispositivo*: **Lingua** (Automatica segue il
browser, English, Italiano) e **Tema**: Scuro, Chiaro, *Buio di sala* (luminosità
minima, rossi cupi, per lavorare al buio dietro le quinte) e Alto contrasto. Si
ricordano per ogni dispositivo, quindi il tablet del direttore di scena e lo
schermo in regia possono essere diversi.
