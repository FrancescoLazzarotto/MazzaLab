# Superfici di controllo: Stream Deck, controller, tablet

MazzaLab non ha un plug-in per una superficie in particolare, perché non serve:
tutto ciò che fa una scatola di pulsanti è un messaggio che il server già capisce.
Scegli il modo in cui la tua superficie sa parlare.

| La superficie sa mandare | Si usa | Porta |
| --- | --- | --- |
| OSC su UDP o TCP | gli indirizzi OSC in stile QLab | 53000 |
| Una riga di testo su TCP | gli stessi indirizzi in testo semplice | 53535 |
| Richieste HTTP (un pulsante "web request") | `POST /api/command` | 53080 |
| Note e CC MIDI | controlli MIDI e trigger dei cue | un ingresso MIDI |
| Tasti | tasti rapidi dei cue | – |

Le porte sono quelle di default; `--osc-port`, `--text-port` e `--http-port` le
cambiano. Se lo show ha parole d'ordine, una superficie ha bisogno di quella per
ciò che fa (*vista*, *controllo* o *modifica*): via OSC si manda prima
`/connect "parola"`; via HTTP si manda come `Authorization: Bearer <parola>` (vedi
[client-api](../protocols/client-api.md#passcodes)).

## Pulsanti che fanno GO, stop e lanciano cue

Gli indirizzi sono nel [documento OSC](../protocols/osc.md). Quelli che una
scatola di pulsanti usa di più:

```
/go                      GO
/go/12                   playhead sul cue 12 e GO
/stop   /pause   /resume ferma, pausa o riprende tutto
/panic                   sfuma tutto
/cue/12/start            avvia subito il cue 12, dov'è il playhead non conta
/cue/12/stop             lo ferma
/cue/12/preview          lo ascolti sull'uscita di ascolto (cuffia)
/playhead/next           sposta il playhead in basso
```

Si mandano come messaggio OSC, o come una riga di testo alla porta TCP 53535
(`/cue/12/start`). Via HTTP le stesse azioni sono JSON:

```
curl -X POST http://show-machine:53080/api/command \
     -H "Content-Type: application/json" -d '{"command":"go"}'
curl -X POST http://show-machine:53080/api/command \
     -H "Content-Type: application/json" -d '{"command":"panic"}'
```

Un cue che esiste solo per essere lanciato da un pulsante (un tuono, un
campanello) può stare anche in un **cart**, una griglia di pulsanti che lo schermo
dell'operatore mostra, e avere un suo **trigger OSC** (scheda Trigger): qualsiasi
messaggio a quell'indirizzo lo avvia, così un pulsante può mandare
`/fx/campanello` senza conoscere il numero del cue.

## Uno Stream Deck

Due strade, nessuna chiede a MazzaLab altro che il suo indirizzo:

- **Bitfocus Companion** (gratuito) pilota uno Stream Deck e parla con MazzaLab
  come "Generic: HTTP Requests" o "Generic: OSC". Aggiungi una connessione a
  `http://<macchina dello show>:53080`, poi dai a ogni pulsante un'azione che
  fa POST di `/api/command` con il corpo JSON qui sopra (`{"command":"go"}`),
  oppure manda `/cue/12/start` via OSC alla porta 53000. Il colore di un
  pulsante può seguire lo show con il riscontro qui sotto. MazzaLab si può
  pilotare da Companion e viceversa: la libreria dei dispositivi ha le voci
  per entrambi.
- **Il software di Elgato** con un qualsiasi plugin "web request" o "HTTP": lo
  stesso URL, metodo POST e corpo JSON, un pulsante per comando. Aggiungi
  l'intestazione `Authorization: Bearer <codice>` se lo show ha dei codici.

Una prima pagina sensata: GO, Stop, Pausa/Riprendi, Panic, playhead avanti e
indietro, e un pulsante per ogni cue della cart.

## Un controller MIDI

In Impostazioni, *MIDI*, i **controlli** associano una nota o un CC su qualsiasi
ingresso a GO, stop, pausa o panic, e ogni cue ha un **trigger MIDI** nella scheda
Trigger. In entrambi premi **Learn** e muovi il controllo: il messaggio viene
letto dal controller.

## Riscontro

OSC `/updates 1` chiede al server di spingere alla superficie ciò che cambia (quale
cue gira, il playhead), così un pulsante può accendersi mentre il suo cue suona; il
formato delle risposte è nel documento OSC.

## Un tablet come scatola di pulsanti

`http://<macchina dello show>:53080/?view=show` è uno schermo fatto apposta: un GO
grande, standby, note, cue in corso, stop e panic. Si installa come app dal menu
del browser.
