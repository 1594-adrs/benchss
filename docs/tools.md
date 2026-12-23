# Lo que ve un modelo

Todos los modelos reciben de `benchss-arena` las mismas herramientas, los mismos textos y los mismos límites. El texto va en inglés y es fijo: una prueba coteja este documento con el código.

## Herramientas

| Herramienta | Descripción | Argumento | Descripción del argumento |
|---|---|---|---|
| `board` | `Show the board.` | ninguno | |
| `legal_moves` | `List legal moves.` | `from`, opcional | `Only moves from this square, e.g. e2` |
| `simulate` | `Preview moves without playing them.` | `moves` | `UCI moves separated by spaces, e.g. e2e4 e7e5` |
| `move` | `Play your move and end your turn.` | `move` | `UCI move, e.g. e2e4` |

Todos los argumentos son cadenas. Se ignoran los espacios de los extremos, las mayúsculas y los campos de más.

### `board`

Mayúsculas blancas, minúsculas negras, siempre con las blancas abajo. Tras `e2e4`:

```
8 r n b q k b n r
7 p p p p p p p p
6 . . . . . . . .
5 . . . . . . . .
4 . . . . P . . .
3 . . . . . . . .
2 P P P P . P P P
1 R N B Q K B N R
  a b c d e f g h
black to move. last: e2e4
fen: rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1
```

Con jaque, la línea de estado dice `black to move, check.`. Si la partida terminó, empieza por `checkmate, white wins.`, `stalemate.`, `draw by repetition.`, `draw by fifty moves.` o `draw by insufficient material.`.

### `legal_moves`

Jugadas en UCI, por orden alfabético y separadas por un espacio. Con `from: "e2"` en la posición inicial devuelve `e2e3 e2e4`. Si no hay ninguna, `none`.

### `simulate`

Prueba hasta 16 jugadas seguidas, de ambos bandos, sin cambiar la partida. Devuelve una línea `simulated:` y el tablero final.

### `move`

Juega y termina el turno. Devuelve `ok`.

## Errores

Un error no termina el turno, pero gasta una llamada. El texto del modelo que se repite en un error se corta a 20 caracteres.

| Situación | Ejemplo | Texto |
|---|---|---|
| Herramienta desconocida | `castle` | `error: unknown tool "castle". Tools: board, legal_moves, simulate, move.` |
| `from` no es texto | `from: 5` | `error: legal_moves needs from as text, e.g. e2.` |
| Falta `moves` | `simulate` sin argumentos | `error: simulate needs moves as text, e.g. e2e4 e7e5.` |
| Falta `move` | `move` sin argumentos | `error: move needs move as text, e.g. e2e4.` |
| No es una casilla | `from: "z9"` | `error: "z9" is not a square. Use e.g. e2.` |
| No es una jugada | `move: "e2e9"` | `error: "e2e9" is not a move. Use UCI like e2e4 or e7e8q.` |
| Jugada ilegal | `move: "e2e5"` | `error: e2e5 is illegal. Call legal_moves.` |
| Un paso simulado no es una jugada | `moves: "e2e4 xx"` | `error: step 2: "xx" is not a move. Use UCI like e2e4 or e7e8q.` |
| Un paso simulado es ilegal | `moves: "e2e4 e2e4"` | `error: step 2: e2e4 is illegal.` |
| La partida acaba antes de ese paso | `moves: "f2f3 e7e5 g2g4 d8h4 a2a3"` | `error: step 5: the game is already over.` |
| Más de 16 jugadas simuladas | | `error: at most 16 moves per simulate.` |
| Simulaciones agotadas | | `error: no simulations left this turn. Call move.` |
| Turno terminado | | `error: your turn is over.` |

## Límites por turno

Por defecto, 30 llamadas, 10 simulaciones y 120 segundos; se configuran por jugador. Toda llamada cuenta, también las que dan error. Cuando queda una sola, el resultado termina con la línea `1 call left. Call move.`. Quien agota las llamadas o el tiempo sin mover pierde la partida.

## Presentación

Se envía una vez por partida, como instrucciones. Para blancas, en una variante con dos piezas nuevas:

```
You play chess as White: uppercase pieces, bottom of the board, your pawns move up. Black is lowercase. The board is never flipped.
Moves are UCI: from-square then to-square, e.g. e2e4. Promotion adds a letter: e7e8q. Castling is the king move: e1g1.
Finish every turn by calling move. Per turn you have 30 tool calls, 10 simulate calls and 120 seconds. If you run out without moving, you lose.
Extra pieces:
A/a = Archbishop: Moves as bishop or knight
C/c = Chancellor (Betza RN)
Pawns promote to: q r b n a c
```

En ajedrez estándar no aparece nada desde `Extra pieces:`.

## Mensaje de cada turno

`Game start. Your move.` en el primer turno, u `Opponent played e2e4. Your move.` después de una jugada rival, y a continuación el tablero.
