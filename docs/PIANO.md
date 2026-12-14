# Piano: MazzaLab oltre QLab

**Obiettivo:** un software di show control migliore di QLab che gira
ovunque: Windows, macOS, Linux, server senza schermo e qualsiasi browser o
tablet come telecomando.

Questo è il piano di tutto il lavoro che manca. È diviso in fasi; dentro
ogni fase le voci sono in ordine di priorità. Spunta le voci man mano
(`- [x]`). Le informazioni su QLab vengono solo dall'analisi clean room in
[qlab-analysis.md](architecture/qlab-analysis.md): niente disassemblaggio,
niente file di QLab nel repository.

## Cosa vuol dire "meglio di QLab"

Tre condizioni, tutte necessarie:

1. **Parità funzionale.** Ogni cosa che un tecnico fa con QLab 5 si fa
   anche con MazzaLab: audio, video, luci, MIDI, timecode, rete,
   collaborazione, script.
2. **Vantaggi che QLab non ha.** Multipiattaforma, interfaccia web su
   qualsiasi dispositivo, file di show in testo, motore deterministico
   (simulazione, test, replay, backup esatto), formati aperti (GDTF,
   CLAP/VST3, schema aperto dei dispositivi), render node remoti, API
   pubblica.
3. **Affidabilità misurata.** Numeri verificati in CI e su hardware vero,
   non impressioni:
   - latenza GO → suono sotto i 5 ms con buffer da 128 campioni;
   - partenze sincronizzate al campione tra cue dello stesso gruppo;
   - 8 ore di show continuo senza xrun né crescita di memoria;
   - 0 crash nella suite di test di carico;
   - failover sul backup in meno di 1 secondo.

## Stato attuale (novembre 2026)

Fatto: modello dei cue e motore deterministico (attese, continue, gruppi
in tutti i modi, fade, panic, undo/redo), file di show versionato, OSC
compatibile con QLab (sottoinsieme, UDP/TCP con SLIP, `/updates`), server
con API HTTP/WebSocket, app desktop con menu File e avviso per le
modifiche non salvate, CLI con simulazione, CI su tre sistemi.

Audio: scelta del dispositivo con frequenza e buffer (cambio a caldo),
matrice di routing per cue, fade integrati, meter di picco per uscita,
precaricamento dei cue al playhead, forma d'onda, modifica del livello
mentre il cue suona.

Rete e MIDI: i Network cue inviano OSC e testo su UDP e TCP verso le
patch di rete dello show; i cue MIDI inviano note, CC, program change,
SysEx e MSC verso le patch MIDI.

Luci: i cue Light impostano canali DMX, fixture e gruppi del patch per
nome, con parametri, colori e tempi di fade; gli universi escono in
Art-Net o sACN.

Affidabilità: autosave delle modifiche non salvate, backup delle ultime
dieci versioni a ogni salvataggio, recupero automatico dopo un crash.

Controllo: cue Load, Reset, Devamp e Target attivi, carico a un punto
qualsiasi con un clic sulla forma d'onda, cue cart, trigger MIDI con
apprendimento, preascolto in cuffia.

Interfaccia: barra dei tipi di cue, selezione multipla, copia/incolla,
duplica, raggruppa, rinumera, drag & drop (riordino e import di file
audio), modifica in linea, inspector a schede con forma d'onda e matrice,
pannello uscita audio, impostazioni (generale, audio, rete, scorciatoie),
modalità Show, segnalazione dei cue rotti, avvisi all'operatore, tasti
rapidi per cue.

Stima della copertura rispetto a QLab: 45–50% delle funzioni. Le
fondamenta (motore, protocollo, server) non vanno riscritte.

## Ordine delle fasi

```
Fase 0 (basi) ──► Fase 1 (audio) ──┬──► Fase 3 (trigger e OSC) ──► Fase 4 (MIDI, timecode, rete)
                  Fase 2 (UI) ─────┘                                     │
                                                                         ▼
                  Fase 5 (luci) ──► Fase 6 (video) ──► Fase 7 (collaborazione e backup) ──► Fase 8 (script e plugin)

Fase 9 (interoperabilità) e Fase 10 (prodotto e qualità) corrono in parallelo a tutto.
```

Dimensioni indicative: S = giorni, M = 1–3 settimane, L = 1–2 mesi,
XL = più mesi.

---

## 0. Subito

- [x] Push di `main`.
- [ ] Controllare che la CI passi su Linux, Windows e macOS (il plugin
      dei dialoghi può richiedere pacchetti di sistema in più su Linux).
- [ ] Rinominare la cartella locale `CuLab` in `MazzaLab`, con tutte le
      sessioni chiuse.
- [ ] Scegliere l'hardware di riferimento per i test: una scheda audio
      multicanale con ASIO, un'interfaccia DMX USB, un controller MIDI, un
      generatore di timecode.

## Fase 0 — Basi comuni (L)

Lavori che servono a tutte le fasi successive. Conviene farli prima.

- [x] **Orologio audio come sorgente del tempo.** Il tempo del motore è
      disciplinato dal contatore di campioni del dispositivo audio: lo segue
      a piccoli passi (al massimo 1 ms ogni 100 ms), senza salti. Senza
      dispositivo, o se si ferma o si riapre, va avanti l'orologio
      monotono; un backup che segue usa i tick del server principale.
      Manca la misura su una scheda vera, su molte ore.
- [x] **Cambio di show senza riavviare il server**: Apri sostituisce lo show
      dentro l'attore, i tablet restano connessi e Salva con nome non ferma
      niente.
- [x] **Impostazioni dello show estese**: ci sono già tutte nei file (patch
      audio, stage video, patch luci, dispositivi MIDI e di rete, mappa dei
      tasti, template dei cue) e i file vecchi si leggono grazie ai valori di
      default. La versione 2 del formato, con i test di migrazione, si fa al
      primo cambio che non sia additivo: finché non serve, alzare il numero
      impedirebbe solo alle versioni vecchie di aprire i file nuovi.
- [x] **Valori `/live`** separati dallo show salvato: una scrittura `/live`
      cambia il cue per la recita, non rende lo show "non salvato" e non
      finisce nel file, nell'autosave né nelle copie. Se poi quel cue viene
      modificato davvero, i suoi valori diventano dello show (granularità per
      cue); Annulla e Ripeti li rendono definitivi.
- [x] **Registro degli input dell'operatore e replay**: ogni GO, stop e
      modifica viene registrato con il suo istante; il replay riproduce una
      recita identica. Serve per il debug e per il backup (Fase 7).
- [x] **Gestione dei media**: cartella dei media dello show, "Consolida"
      (copia nella cartella i media che stanno altrove), ricollegamento dei
      file mancanti per nome in una cartella scelta, e avviso quando un file
      cambia su disco (l'audio rilegge la durata e rimisura la loudness).
- [x] **Autosave, backup a rotazione e recupero dopo un crash**.
- [x] **Registro dei backend di uscita**: audio, luci e MIDI si riavviano
      senza fermare il server (`POST /api/outputs/{name}/restart`, pulsanti
      nel pannello diagnostica); la configurazione si applica già da sola a
      ogni modifica delle impostazioni (`Output::sync`). Lo schermo nativo è
      un processo a parte che si collega e si riconnette da solo.
- [x] **Pannello diagnostica** (dalla riga in basso, sulla connessione):
      carico del thread audio con l'andamento dell'ultimo minuto, callback in
      ritardo (i probabili xrun), uptime, client collegati, cue in corso e
      registro degli input. La memoria e la latenza non sono riportate.

## Fase 1 — Audio (XL)

Parità con QLab e poi oltre.

### Dispositivi e routing
- [x] Elenco e scelta del dispositivo, frequenza di campionamento e
      dimensione del buffer.
- [ ] Driver a bassa latenza: ASIO su Windows c'è come opzione di
      compilazione (`--features asio`, verificata in CI; manca la prova
      su una scheda vera e la licenza Steinberg per distribuirla).
      CoreAudio su macOS è già il default; mancano JACK e PipeWire su
      Linux.
- [ ] Più dispositivi insieme, con compensazione della deriva di clock.
- [ ] **Patch di uscita** con nome: per ogni canale del dispositivo ci sono
      nome, livello, mute, polarità e ritardo fino a 500 ms (Impostazioni,
      Audio; si applicano dopo il mix, anche ai meter). Manca il raggruppare
      più dispositivi in una patch, che dipende dall'uscita su più
      dispositivi qui sotto.
- [x] **Matrice per cue**: canali del file → uscite della patch, con
      livello per incrocio.
- [x] Uscita di preascolto (cuffia) separata, per provare un cue senza
      mandarlo in sala.

### Riproduzione
- [x] Precaricamento (autoload): i cue audio al playhead sono decodificati
      prima del GO.
- [x] Partenze allineate al campione per i cue che partono nello stesso
      istante (gruppi timeline): i comandi di un GO arrivano al thread audio
      tutti insieme, quindi cominciano nello stesso buffer.
- [x] Slice e loop per slice; il cue Devamp funziona davvero.
- [x] Cambio di velocità con intonazione mantenuta: `keep_pitch` sul cue Audio,
      con un WSOLA scritto qui (nessuna libreria, quindi nessuna licenza da
      verificare), tra 0,25 e 4 volte. Un phase vocoder renderebbe meglio il
      materiale tonale a velocità molto basse.
- [x] Fade integrati in apertura e chiusura di ogni cue.
- [ ] Formati: WAV (16 e 24 bit), AIFF, FLAC, MP3, AAC, Vorbis e l'audio di
      MP4 e MOV si aprono e si decodificano (un test per formato, in CI con
      FFmpeg). Opus (e WMA, AC-3...) passa da FFmpeg quando ce n'è uno che
      funziona (decisione: nessun decoder in Rust puro né libopus, per non
      legare la licenza); senza FFmpeg Opus non si apre. Verificato solo in CI
      su Linux, dove c'è FFmpeg.
- [x] Probe della durata anche quando un file viene cambiato dalla UI.

### Fade e dinamica
- [x] Fade cue: livello assoluto o relativo, livelli per incrocio della
      matrice, stop del cue di destinazione alla fine, curva lineare o a S;
      su un group sfuma tutti i suoni dentro. Mancano i fade di velocità e le
      curve personalizzate.
- [x] Fade and stop others (stessa lista, tutte le liste) e duck others con
      ripristino automatico, dall'inspector dei cue Audio e Video.
- [x] Normalizzazione del volume in LUFS, con analisi in background (obiettivo in
      Impostazioni, Audio; il volume misurato e il compenso nell'inspector e nel
      pannello Media).

### Misura ed effetti
- [ ] Meter peak, RMS e LUFS: per ogni canale di uscita ci sono picco e RMS
      (barra piena = RMS, barra tenue = picco) e la loudness momentanea del
      mix (K-weighted su circa 400 ms) è nel pannello Audio; ogni suono in
      corsa ha il suo picco nei cue attivi. Mancano i meter per patch.
- [x] Effetti integrati sulle uscite: EQ parametrico (fino a 8 bande: picco,
      shelf, passa alto e basso), compressore, limitatore con lookahead ed eco
      con feedback, in catena sul mix dopo il master e prima dei canali
      (Impostazioni, Audio). Cambiare un effetto lo fa ripartire da zero. Per
      cue e per singola uscita servono le patch di uscita.
- [ ] **Plugin CLAP e VST3** su cue e uscite, su tutti i sistemi (QLab
      supporta solo Audio Unit, quindi solo macOS). Decisione di progetto: i
      plugin audio di terzi girano **in un processo separato** (un host che
      scambia blocchi di campioni con il mixer su memoria condivisa), perché un
      plugin che si pianta non deve portarsi via lo show; il mixer, se l'host
      sparisce, lascia passare il suono senza l'effetto. Prima CLAP (formato
      aperto e semplice), poi VST3. Non iniziato: serve almeno un plugin vero
      per provarlo.
- [x] **Spazializzazione a oggetti** (VBAP/DBAP) su configurazioni
      multi-altoparlante, con editor grafico della sala: la sala ha gli altoparlanti
      (posto in cm dall'ascoltatore e uscita), un cue Audio ha un posto nella sala e
      ne esce la matrice, un Fade sposta il suono nel suo tempo. VBAP è a due
      dimensioni. Un Fade può anche far percorrere al suono una traiettoria
      (`path`, da 2 a 32 punti, passo regolare per tutta la durata; il mixer la
      percorre a tappe di 80 ms al massimo). Manca il 3D (altezza).

### Ingressi
- [ ] Mic cue: un ingresso dal vivo (dispositivo, canali, livello, fade in,
      matrice) attraverso le uscite dello show, con effetti propri (come sui cue
      Audio: `sound_effects`, equalizzatore, compressore, limiter, eco, letti
      all'avvio). Manca una misura della latenza.

### Prove
- [x] Benchmark del mixer e test di carico (128 voci): 128 voci stereo, metà
      ricampionate, con fade e canali di uscita attivi, occupano il 30% di un
      core in release (una macchina di sviluppo); il test in CI fallisce sopra
      il 60%. Il costo grosso era il calcolo del guadagno da dB a ogni frame.
- [x] Misura in CI della parte software della latenza: da GO dato al server
      a quando l'uscita riceve il cue che parte (`tests/latency.rs`): mediana
      0,9 ms e 99° percentile 2,8 ms in una build di debug; il test fallisce
      sopra 20 ms e 250 ms.
- [ ] Misura della latenza GO → suono su hardware vero (a questa va aggiunto il
      buffer della scheda: 2,7 ms a 128 campioni e 48 kHz).
- [x] Prova di durata del motore (`crates/mazzalab-engine/tests/soak.rs`): 8 ore
      dell'orologio dello show, 400 GO, tutto in meno di un secondo; a ogni
      ciclo non resta niente in corso, programmato o caricato, e gli eventi si
      svuotano, quindi nulla cresce con la durata. Due esecuzioni danno lo stesso
      risultato.
- [ ] Test di durata di 8 ore senza xrun su hardware vero (richiede la
      scheda audio di riferimento).

## Fase 2 — Interfaccia operatore (XL)

### Editing
- [x] Trascinare i cue per riordinarli e spostarli nei gruppi
      (`move_cue` è già nel server).
- [x] Trascinare file dal sistema operativo o dal browser per creare cue.
- [x] Copia, incolla, duplica; selezione multipla e modifica di gruppo
      nell'inspector.
- [x] Rinumerazione e auto-numerazione con passo configurabile.
- [x] Template dei cue: si salva la cue selezionata e si crea da un menu nella barra.
- [x] Ricerca e filtri (per tipo, colore, flag, testo in numero, nome e note).
- [x] Gestione delle cue list: aggiungere, rinominare, eliminare, anche
      liste cart, e due liste affiancate (per dispositivo).
- [x] Inspector completo per ogni tipo di cue che ha un motore dietro. Camera
      ha solo i campi comuni: i suoi campi arrivano con il motore (fase 6).
- [x] Browser dei media, con caricamento dei file anche da tablet.

### Viste
- [x] Forma d'onda con zoom, punti di inizio e fine, slice e fade
      trascinabili, preascolto. Manca lo scrub.
- [x] Vista timeline per i gruppi timeline, con i pre-wait modificabili
      graficamente (trascinando le barre).
- [x] Cue cart: griglia di pulsanti per gli effetti a chiamata.
- [ ] Pannello dei cue attivi: pausa, stop, avanzamento, tempo residuo e
      "Sfuma" (comando `fade_out`, che non tocca lo show) e il livello di ogni
      suono in corsa (picco di ogni voce, nel messaggio `meters`) ci sono.
- [ ] Pannello impostazioni dello show: nome, doppio GO e durata del panic
      ci sono (Impostazioni, Show). I cue di apertura (che QLab non ha) sono
      un trigger "all'apertura dello show": il cue parte quando il server si
      avvia o si apre lo show. Anche la chiusura: un trigger "alla chiusura" che il server
      (`mazzalab-server`, Ctrl+C) esegue aspettando che i cue finiscano, fino a
      `--close-wait`; l'app desktop lo fa all'uscita (30 s).

### Modalità di lavoro
- [x] Modalità show e modalità edit; la modalità show si blocca con un PIN
      (per dispositivo: chi lo ha fa tornare in edit), e le parole d'ordine
      dello show danno ruoli diversi (vista, controllo, modifica).
- [ ] Mappa dei tasti configurabile: i tasti del trasporto (GO, stop, pausa,
      standby, panic) si cambiano per dispositivo, e si può dare un tasto anche a
      standby, avvio e reset del cue selezionato; mancano gli altri tasti.
- [x] Vista "solo show" per tablet (`/?view=show`): GO grande, standby, note,
      cue in corso, stop e panic.
- [x] App web installabile (PWA): manifest e service worker che tiene la
      shell, e la connessione riprova da sola.

### Qualità dell'interfaccia
- [ ] Accessibilità: uso completo da tastiera, screen reader, contrasto
      alto, ingrandimento (punto debole di molti software da palco). Fatti:
      etichette sui pulsanti, annunci di GO e standby, movimento ridotto,
      tema ad alto contrasto, anello di focus, forma d'onda da tastiera (frecce,
      Home/Fine, zoom, taglio di una slice). Manca la prova con uno screen
      reader vero.
- [x] Temi chiaro, scuro, "buio di sala" a luminosità minima e alto contrasto.
- [x] Sistema di traduzioni aperto oltre a IT/EN: un JSON per lingua, inglese
      come riferimento, test sulle chiavi (`docs/translating.md`).
- [x] Test end-to-end dell'interfaccia: `npm run e2e` apre la UI compilata
      in un Chrome vero contro un server vero (cue Script e Luci con "mantieni
      la scena"), in CI nel job `e2e`. Mancano i test visivi (screenshot).

## Fase 3 — Trigger, OSC e API (L)

- [x] Trigger dei cue: tasti rapidi, MIDI, timecode, orario (con i giorni
      della settimana), messaggi OSC in ingresso, in una scheda Trigger.
- [x] Calendario con date: l'orario può valere da una data a un'altra
      (`from`, `until`, comprese), oltre ai giorni della settimana.
- [ ] "Second trigger" (un secondo evento che avvia il cue dopo il primo).
- [x] `load` e `preview` sui cue.
- [ ] **OSC completo**: coprire i circa 1.100 metodi documentati da QLab,
      in ordine di uso reale, con test di conformità basati sulla
      documentazione pubblica. Fatti: trasporto, selezione, playhead, azioni
      dei cue (`load` con tempo, `panic`), proprietà di base e di avanzamento,
      `cueTargetNumber`/`cueTargetID`/`fileTarget`, `/new`, `/delete`,
      `/undo`, `/redo`, e le proprietà di riproduzione (`startTime`, `endTime`,
      `rate`, `playCount`, `infiniteLoop`, `layer`, `opacity`) e i livelli
      dei cue audio (`level/0/0` e i crosspoint `level/{r}/{c}`) e `preview`
      (l'ascolto in cuffia), `/save` e le proprietà `text`, `stage`, `patch`,
      `holdLook` e `commands`. Mancano le altre proprietà per tipo e le
      impostazioni.
- [x] Porta OSC in testo semplice (TCP 53535, una riga per messaggio, senza
      risposte), `/udpReplyPort` per client, indirizzi con
      `/workspace/{id o nome}` e `/alwaysReply`.
- [x] Password e permessi (view, edit, control) per OSC e web, con la
      schermata del codice e i comandi disattivati nell'interfaccia.
- [x] **API pubblica documentata**: OpenAPI 3.1 per l'HTTP e JSON Schema dei
      messaggi WebSocket (`docs/protocols`, controllati in CI), e piccoli SDK per
      JavaScript (`sdk/js`) e Python (`sdk/python`), non pubblicati.
- [ ] Superfici di controllo: Stream Deck e controller MIDI con
      apprendimento ("learn") dei comandi. Il controller MIDI con learn c'è
      (controlli del trasporto e trigger dei cue) e la guida
      `control-surfaces.md` dice come pilotare lo show da qualsiasi superficie
      (OSC, testo, HTTP); per lo Stream Deck c'è la ricetta con Bitfocus Companion o con un plugin
      "web request"; manca un profilo pronto da importare.
- [x] Annuncio del server sulla rete (mDNS: `_mazzalab._tcp` e `_osc._udp`),
      così i tablet lo trovano da soli; `--no-announce` lo spegne.

## Fase 4 — MIDI, timecode e dispositivi di rete (L)

- [x] MIDI in ingresso e in uscita (`midir`): note, CC, program change e
      SysEx in uscita; note, CC e program change in ingresso, come trigger
      dei cue e dei comandi del trasporto, con apprendimento dal controller.
- [x] MSC in uscita e in ingresso: un messaggio MIDI Show Control da un
      ingresso MIDI, per il device ID dello show o per tutti (127), fa GO,
      start, stop, pausa, ripresa, reset e sposta il playhead.
- [x] MIDI File cue: legge file MIDI standard (formato 0 e 1, con cambi di
      tempo, divisione in battiti o SMPTE), li suona su una patch MIDI alla
      velocità voluta, con pausa (note spente), stop e partenza da un punto
      (con programmi e controller precedenti). La durata del cue è quella del
      file. Manca la sincronia col timecode dello show.
- [x] Timecode MTC e LTC in uscita, MTC e LTC in ingresso, tutti i
      formati di frame (drop frame compreso); l'LTC si legge da un canale
      di un ingresso audio, col frame rate riconosciuto dal segnale.
      Mancano l'inseguimento con freewheel e i comportamenti di partenza
      e arresto (skip, lookback, start all...).
- [x] Network cue che inviano davvero: OSC su UDP e TCP, UDP e TCP semplici,
      HTTP (GET e POST, senza TLS), WebSocket, e il fade dei valori OSC
      (`0.0>1.0` nella durata del cue).
- [ ] **Schema aperto e versionato** per le descrizioni dei dispositivi
      (`docs/protocols/device.schema.json`, versione 1, e `devices.md`): un
      dispositivo ha protocollo, porta e comandi con segnaposto. Il server li
      elenca (`GET /api/devices`); nell'interfaccia si aggiunge una patch da un
      dispositivo noto e un cue Network ne sceglie i comandi. Le proprie si mettono in una cartella `devices`
      accanto allo show, o si aggiunge un file da Impostazioni, Network
      (`POST /api/devices`); un modulo (Impostazioni, Network, «Scrivi una
      descrizione…») li scrive: comandi, parametri con tipo, predefinito e
      intervallo, con gli errori mostrati prima di salvare.
- [ ] Libreria iniziale di dispositivi (ci sono: proiettore PJLink, relè
      Shelly, mixer X32/M32, Resolume Arena, consolle ETC Eos, Companion, QLab,
      un altro MazzaLab; PTZ Panasonic e PTZOptics, Q-SYS Core, registratore HyperDeck; mancano altri
      PTZ e processori audio) in un repository pubblico aperto ai contributi.

## Fase 5 — Luci (XL)

- [x] Uscita Art-Net e sACN (E1.31) con priorità, per universo e con indirizzo
      del nodo, con sincronizzazione (ArtSync; universo di sync 63999 per sACN).
- [ ] Interfacce DMX USB: l'Enttec DMX USB Pro (e le compatibili, come DMXking
      ultraDMX) c'è, come uscita `enttec_pro` su una porta seriale (messaggi
      con etichetta 6, provati con una porta finta; manca la prova su un
      dispositivo vero). Le porte del computer si propongono nell'interfaccia (`GET /api/serial`).
      Manca l'Enttec Open DMX, che chiede il break a mano dal computer.
- [ ] RDM: scoperta e indirizzamento delle fixture dalla rete.
- [ ] Patch delle fixture con import di **GDTF** e della **Open Fixture
      Library** (formati aperti, dove QLab usa un formato suo). Fatto l'import
      dei file `.json` della Open Fixture Library e dei file `.gdtf`
      (modalità, canali fini, nomi dei parametri); mancano le fixture a
      matrice, la geometria e i valori dei canali di GDTF.
- [x] Light cue con comandi testuali in stile console (`1 thru 10 @ 50`),
      fixture e gruppi per nome, parametri e colori. Palette con nome
      (`front wash @ $warm`, anche per un parametro: `pan @ 25`). Una riga può
      avere un tempo suo (`@ 50 fade 3`), al posto della durata del cue, e un ritardo
      (`delay 2`).
- [ ] Effetti: fatti chase, onde (sine, ramp, square) e random, come righe
      `selezione effect tipo rate/depth/spread` di un cue Luce con "mantieni la
      scena" (moltiplicano il livello della scena). Fatti l'arcobaleno sui
      colori RGB e il cerchio su pan e tilt. Manca la modalità tracking
      opzionale.
- [x] Merge HTP/LTP tra più cue attivi: un cue Luci con "mantieni la scena"
      è un livello a parte (intensità HTP, colori e posizioni LTP) finché non
      viene fermato; i cue normali restano il livello di tracking.
- [x] Programmer con "registra nel cue": nel pannello DMX si scrivono righe
      che vanno subito sulle luci (messaggio `programmer`, senza toccare lo
      show) e si scrivono nel cue Luce selezionato. Il pannello DMX è la
      vista dal vivo degli slot accesi.
- [ ] Visualizzatore 2D del palco: il pannello DMX mostra il palco dall'alto con
      ogni fixture accesa del suo colore e della sua intensità, e si trascinano
      al loro posto (`x` e `y` in percentuale). Manca la forma della luce
      (coni, fasci, pan e tilt) e il 3D.

## Fase 6 — Video (XL)

### Motore
- [x] Renderer `wgpu` (Vulkan, Metal, DirectX 12) a schermo intero:
      `mazzalab-screen` segue un server come lo stage del browser, decodifica
      i video, li compone con la stessa geometria (adattamento, posizione,
      scala, rotazione, ritaglio, opacità, ordine di layer) e li mostra su una
      finestra, a schermo intero sul display assegnato allo stage (provato
      aprendo la finestra su questa macchina e con test di compositore e
      pipeline; i fotogrammi video reali si provano in CI). Il testo è
      disegnato coi font di sistema (cosmic-text): carattere, dimensione,
      colore, allineamento, grassetto, corsivo, interlinea, larghezza e
      riquadro, controllato su uno screenshot. Mancano l'audio dei video
      (esce dal browser dello stage), più stage in un solo processo e il
      ritorno automatico se la GPU si perde.
- [ ] Stage composti da superfici, con layer, opacità, metodi di fusione e
      geometria (posizione, scala, rotazione 3D, ancoraggio).
- [x] Decodifica con FFmpeg come processo separato (`mazzalab-decode`): niente
      linking, quindi nessuna questione di licenza; trova un `ffmpeg` che
      parte, legge dimensioni, frequenza e durata, decodifica in avanti su un
      thread e riparte dove l'orologio salta o il loop ricomincia.
- [ ] HAP decodificato su GPU, decodifica hardware (NVDEC, VideoToolbox,
      D3D11VA, VAAPI).
- [ ] Sincronia audio/video frame-accurata sull'orologio audio.
- [x] Fade di opacità e geometria, lineari o a S, da dove il cue si trova.
- [x] Effetti sull'immagine: luminosità, contrasto, saturazione, tinta, grigi,
      seppia, inverti e sfocatura sul cue Video; il browser li mostra come filtri CSS
      e lo stage nativo li applica nello shader WGSL (una matrice per i colori, una
      gaussiana a 81 campioni per la sfocatura, che si ricava dagli stessi pixel di
      stage). Resta da fare l'effetto sul cue Mic.

### Cue
- [x] Video cue e Text cue su stage, con layer, opacità, fade di opacità,
      trim, velocità, loop e fermo sull'ultimo fotogramma.
- [x] Geometria: adattamento allo stage, posizione, scala, rotazione e
      ritaglio, in pixel dello stage (ogni stage ha una risoluzione), con
      un'anteprima nell'inspector in cui trascinare l'immagine.
- [x] Stile del testo: carattere, dimensione, colore, allineamento,
      grassetto, corsivo, interlinea, larghezza a capo, riquadro dietro.
- [ ] Testo ricco (stili diversi nello stesso cue), rotazione 3D, Camera
      cue.

### Proiezione
- [x] Edge blending con gamma, correzione prospettica dei quattro angoli e griglia
      di allineamento, per ogni stage nativo (Impostazioni, Stage, «Uscita al
      proiettore»): lo shader di presentazione riporta ogni pixel d'uscita al punto
      dello stage (omografia inversa) e sfuma i bordi come la luce sommata di due
      proiettori fa 1.
- [x] Warping oltre la prospettiva: una griglia 5×5 di punti (spline di
      Catmull-Rom, liscia e esatta in ogni punto) sopra la correzione degli
      angoli, e fino a quattro maschere poligonali (3-8 angoli) che restano
      nere; si trascinano su un disegno dell'uscita nelle Impostazioni.
- [ ] Griglia con più punti, warping a curve di Bézier e maschere sfumate.

### Condivisione video
- [ ] NDI in ingresso e in uscita, Syphon (macOS), Spout (Windows),
      PipeWire (Linux).

### Oltre QLab
- [ ] **Render node remoti**: macchine senza interfaccia che fanno solo
      uscita video e ricevono ordini dal server principale, in sincronia.
- [x] Anteprima delle uscite video nell'interfaccia web e sui tablet: il
      monitor dello stage nel pannello laterale.
- [x] **Stage nel browser**: qualsiasi finestra a `/?stage=Nome` è
      un'uscita video, anche su un altro computer della rete, in sincronia
      con l'orologio del server e con la decodifica hardware del browser.
      Resta da fare il renderer nativo (`wgpu`) per edge blending,
      warping e HAP.
- [x] **Stage sui monitor**: l'app desktop mette ogni stage a schermo
      intero sullo schermo che gli è assegnato (menu Video, Ctrl+Maiusc+D,
      o il pulsante sul monitor dello stage), con l'audio senza clic e le
      finestre che seguono rinomine, cambi di schermo e cambi di show.

## Fase 7 — Collaborazione e ridondanza (L)

- [ ] Più operatori sullo stesso show: i permessi ci sono (parole d'ordine con
      ruoli view, control, edit) e ora si vede chi è connesso e quale cue ha
      aperto per modificarlo (un segno sul cue e le iniziali nella barra, nome
      scelto in Impostazioni). È una cortesia, non un blocco: niente viene
      rifiutato. Il blocco per cue c'è (`locked`: non si modifica, sposta né elimina, e salva con lo
      show); mancano gli utenti con account.
- [x] Modalità show che rende i collaboratori solo spettatori: il lucchetto
      nella barra blocca lo show contro le modifiche di tutti (restano la
      conduzione e la vista), chi potrebbe modificare lo sblocca; sta in
      memoria e finisce al riavvio del server.
- [x] **Backup caldo**: la macchina di backup riceve lo stesso registro di
      input (Fase 0), calcola lo stesso stato grazie al motore
      deterministico e subentra dopo un secondo di silenzio. Confronto
      continuo dello stato tramite hash (ogni 250 ms). Il backup scarica da solo i
      media dal server principale (`--follow-media` sceglie la cartella) e li
      riguarda dopo ogni modifica; il menu Server dell'app desktop
      (e la pagina `/backup`) avvia e ferma il seguire. Se il backup entra a
      show avviato, i suoni, i video e i testi già in corso partono anche
      lì, da dove sono (non si ripetono MIDI, rete e luci, che il principale
      ha già fatto); i cue in pausa no.
- [ ] Sincronizzazione dei media tra macchine principale e render node (tra
      principale e backup c'è). Oggi si copiano solo i percorsi relativi
      alla cartella dello show: gli altri vanno prima consolidati.
- [x] `mazzalab diff` e `mazzalab merge` degli show per lavorare con git.
      Il diff (`mazzalab diff a b [--json]`: cue aggiunti, tolti, spostati e
      cambiati per id, liste e impostazioni; esce con 1 se differiscono). Il
      merge a tre vie unisce per id (cue, gruppi, liste) e per campo, tiene il
      nostro lato nei conflitti e li elenca (esce con 1): è usabile come merge
      driver di git. Un merge di impostazioni con liste senza id (fixture,
      patch) vale per intero la lista, quindi un conflitto se la cambiano in due.

## Fase 8 — Script e plugin (L)

- [x] Script cue in Lua (`mlua`, Lua 5.4) isolato: niente file, rete, orologio
      né numeri casuali; i limiti sono di istruzioni e di memoria, non di
      tempo, così backup e replay arrivano allo stesso stato. Lo script
      chiede azioni (GO, start, stop, OSC…) che lo show esegue alla fine;
      se fallisce non ne esegue nessuna. Legge anche tipo,
      fase, tempo trascorso e durata di un cue e il playhead. Manca un modo di
      aspettare dentro lo script.
- [x] API per i plugin, versione 1 (`docs/protocols/plugins.md`): una cartella
      in `plugins/` accanto allo show con un manifesto; aggiunge pannelli
      dell'interfaccia (in una sandbox, con un ponte di messaggi per leggere lo
      show e, se il plugin è fidato, mandare comandi) e descrizioni di
      dispositivi. Nuovi tipi di cue e backend di uscita non ci sono: un
      programma che li vuole gira in un altro processo sull'API client, così un
      suo guasto non tocca lo show (decisione).
- [x] Versionamento dell'API dei plugin (`api` nel manifesto, un server carica
      solo la sua versione) e firma: SHA-256 di ogni file, firma Ed25519,
      `trusted-keys.txt`, e `mazzalab plugin keygen|seal|check`.
- [ ] Catalogo di plugin e dispositivi.

## Fase 9 — Interoperabilità e documenti per la compagnia (M)

- [x] **Controllo pre-show**: un'unica verifica (`GET /api/preflight`, e il
      pulsante nella barra) che segnala media mancanti, target mancanti o
      sbagliati, patch e stage inesistenti, comandi luci illeggibili, gruppi
      vuoti, numeri e trigger doppi. Non controlla i dispositivi audio e MIDI.
- [x] Stampa ed esportazione della lista cue (PDF dalla stampa del browser,
      CSV) per direttore di scena e tecnici.
- [x] Import di liste cue da CSV (colonne per nome, inglese o italiano), con
      anteprima prima di applicare.
- [ ] Import di show QLab: solo dopo una verifica legale
      (direttiva UE sul software, art. 6) e con un workspace di esempio.

## Fase 10 — Prodotto e qualità (continuo)

### Distribuzione
- [ ] Installer firmati: Windows (MSI/NSIS), macOS (DMG notarizzato),
      Linux (AppImage, deb, rpm, Flatpak). Fatto: il workflow `release.yml`
      costruisce NSIS e MSI (Windows), DMG (macOS), AppImage e deb (Linux), a
      mano o con un tag `v*` in una bozza di release (`docs/release.md`); firma
      di Windows con `signtool` se ci sono i segreti. Manca il certificato (un
      acquisto), la notarizzazione macOS, rpm e Flatpak, e non è mai stato
      eseguito.
- [ ] Aggiornamento automatico con canali stable/beta e ritorno alla
      versione precedente; mai durante uno show.
- [ ] Server senza schermo per Linux ARM (Raspberry Pi e simili): il job di CI
      `linux-arm` (runner ARM nativo di GitHub, solo su `main`) compila e prova
      `mazzalab-server` e `mazzalab`, e ne pubblica i binari come artefatto.
      Da confermare alla prima esecuzione (il runner ARM è gratuito solo per i
      repository pubblici) e da provare su un Raspberry vero.
- [x] Show recenti nel menu File (app desktop): gli ultimi dieci, salvati tra
      una sessione e l'altra; uno che non c'è più viene tolto.
- [ ] Licenza e attivazione. Decisione presa: il software resta proprietario
      (tutti i diritti riservati, come da ADR) e **non ha attivazione né
      controlli online**: uno show non deve mai dipendere da un server di
      licenze. Resta da fare il testo della licenza d'uso e il prezzo, che sono
      commerciali.

### Affidabilità
- [ ] Suite di test su hardware vero, eseguita prima di ogni rilascio.
- [x] Segnalazione dei crash, solo con il consenso dell'utente: un guasto
      (panic) scrive un rapporto di testo in `crashes/` accanto allo show
      (versione, sistema, dove si è fermato, messaggio, stack; niente dello
      show). Non parte mai nulla da solo: all'avvio un avviso dice che c'è un
      rapporto, e Impostazioni, Generale lo elenca per scaricarlo o cancellarlo
      (`/api/crashes`). Mandarlo è un gesto dell'operatore.
- [ ] Misura in CI degli obiettivi della sezione "Cosa vuol dire meglio di
      QLab". In CI ci sono: carico del mixer (128 voci), latenza del percorso
      software, prova di durata del motore e failover del backup (test
      `follow`). Mancano quelli che chiedono hardware: latenza fino al suono,
      xrun in 8 ore, partenze allineate al campione su una scheda vera.

### Documentazione
- [x] Guida utente in italiano e in inglese (`docs/user-guide`): descrive
      quello che c'è oggi e va tenuta aggiornata con le funzioni nuove.
- [x] Show di esempio e tutorial: `examples/shows/theatre.mazzalab` (si riscrive
      con `mazzalab new --example theatre`) e `docs/user-guide/tutorial.md`.
- [x] Fine riga unificati (LF) con `.gitattributes`.

---

## Fatto in parte

Voci ancora aperte qui sopra di cui esiste già un pezzo:

- **Gestione dei media**: i file importati dalla UI finiscono in `media/`
  accanto allo show (stesso file = nessuna copia doppia). "Consolida" e il ricollegamento dei file mancanti per nome stanno nel
  pannello Media (un solo annulla ciascuno). Un media che cambia su disco
  viene segnalato e riletto.
- **Registro dei backend di uscita**: audio, luci e MIDI si riaprono senza
  fermare il server (Diagnostica); mancano video e dispositivi di rete.
- **Precaricamento**: i cue al playhead (e quelli nei gruppi al playhead)
  sono decodificati prima del GO. Manca la misura della latenza GO → suono.
- **Meter**: picco, RMS e LUFS momentaneo per uscita, e il picco di ogni
  suono in corsa. Mancano i meter per patch.
- **Forma d'onda**: disegno, inizio e fine trascinabili, cursore di
  riproduzione, fade disegnati, marcatori di slice (Alt+clic per tagliare,
  trascinabili) con le ripetizioni di ogni slice, zoom, uso da tastiera.
  Manca lo scrub.
- **Cue list**: aggiungere, rinominare, eliminare, due liste affiancate.
- **Impostazioni dello show**: nome, doppio GO, panic, audio, patch di
  rete, MIDI, luci, stage, parole d'ordine; i cue partono all'apertura
  dello show (trigger) e alla chiusura del server.
- **Modalità show/edit**: il blocco delle modifiche si protegge con un PIN
  per dispositivo; le parole d'ordine dello show danno i ruoli.
- **Network cue**: OSC su UDP e TCP, testo su UDP e TCP, HTTP, WebSocket e
  i fade dei valori OSC. L'HTTP è solo in chiaro (niente TLS).
- **Luci**: uscita Art-Net e sACN (unicast, broadcast o multicast), Light
  cue con comandi in stile console (`1 thru 10 @ 50`, `2/7 @ full`,
  `all @ out`) e tempo di fade, i look si sommano come su una console
  tracking, monitor dei canali accesi. Patch delle fixture con tipo e
  canali, gruppi anche annidati, chiamati per nome nei cue
  (`front wash @ 75`, `spot.pan @ 50`, `cyc @ #ff8000`, CMY compreso).
  Import delle fixture dalla Open Fixture Library e programmer nel pannello
  DMX; effetti chase, onde, random, arcobaleno e cerchio sulle scene
  mantenute, tempi e ritardi per riga, palette, import GDTF e un palco visto
  dall'alto. Mancano interfacce DMX USB, RDM e fixture a matrice.
- **MIDI**: in uscita note, CC, program change, SysEx e MSC verso le
  patch MIDI dello show; in ingresso note, CC, program change e MSC da
  tutti gli ingressi; il MIDI File cue suona file MIDI standard.
- **Timecode**: il cue Timecode genera MTC verso una patch MIDI o LTC su
  un'uscita della scheda audio (verificato sulla scheda), in tutti i
  formati, drop frame compreso; l'MTC in ingresso si vede nella barra di
  stato e fa partire i cue col trigger timecode quando ci passa sopra in
  avanti (un salto non fa partire niente); lo stesso vale per l'LTC letto
  da un ingresso audio, con il frame rate riconosciuto dal segnale.
  Manca l'inseguimento (chase).
- **Trigger dei cue**: tasti rapidi e messaggi MIDI per cue, con
  apprendimento dal controller; GO, stop, panic e playhead comandabili via
  MIDI; trigger da timecode, da un indirizzo OSC qualsiasi (con `*` e
  `?`) e dall'orario, nei giorni e nelle date scelti; all'apertura dello show
  e alla chiusura del server. Manca il second trigger.
- **Slice e Devamp**: un cue audio si divide in slice, ognuna con le sue
  ripetizioni o in loop fino al devamp; il Devamp chiude il passaggio in
  corso e passa alla slice successiva senza buchi, al campione (verificato
  sulla scheda audio), o chiude il cue nell'ultima.
- **Video**: cue Video e Testo su stage nominati, a layer, con opacità,
  geometria (adattamento, posizione, scala, rotazione, ritaglio) e fade
  di entrambe, pausa, ripresa, carico a un punto e fine segnalata dallo
  stage; il testo ha carattere, colore, allineamento e riquadro. Ogni
  browser che apre `/?stage=Nome` è un proiettore, e il pannello laterale
  mostra lo stage dal vivo; l'app desktop apre gli stage a schermo intero
  sui monitor assegnati. L'audio dei video esce dal browser dello stage.
  Mancano il renderer nativo, edge blending e warping, NDI/Spout/Syphon e
  il Camera cue.
- **Avvisi**: file illeggibili, patch mancanti e dispositivi assenti
  arrivano all'operatore come notifiche; il controllo pre-show unico non guarda i dispositivi.

## Fatto

- [x] Scelta del dispositivo audio, frequenza e buffer, con ripiego
      sull'uscita predefinita se il dispositivo dello show manca.
- [x] Matrice di routing per cue, fade integrati, livello modificabile
      mentre il cue suona.
- [x] Upload dei media dalla UI e lettura automatica di durata e canali.
- [x] Comandi `batch` (più modifiche, un solo undo) e `set_numbers`.
- [x] Editing nella UI: selezione multipla, copia/incolla, duplica,
      raggruppa, rinumera, drag & drop, modifica in linea.
- [x] Finestre di apertura e salvataggio nel menu File (Nuovo, Apri,
      Salva, Salva con nome).
- [x] Avviso alla chiusura, e prima di Nuovo e Apri, se ci sono modifiche
      non salvate.
