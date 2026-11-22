# Piezas y variantes

Cómo describir una variante en JSON y el subconjunto de notación Betza que acepta `benchss-rules`. Todo lo que aquí se dice sobre movimientos se midió con el binario de referencia de Fairy-Stockfish (commit `52838835f7234e29fb48fd88eb39fb3c7e46fcfa`). Las pruebas de `crates/rules/src/betza.rs` fijan los vectores, las casillas de bloqueo de `n` y los alcances; el comportamiento de `p`, `g` y los deslizadores frente a piezas lo comprueban las pruebas de posición y el diferencial.

## Formato JSON de una variante

```json
{
  "name": "capablanca-mini",
  "pieces": [
    { "letter": "a", "name": "Archbishop", "betza": "BN", "description": "Moves as bishop or knight" },
    { "letter": "c", "name": "Chancellor", "betza": "RN" }
  ],
  "start_fen": "rnabkbcr/pppppppp/8/8/8/8/PPPPPPPP/RNABKBCR w KQkq - 0 1",
  "promotion": ["q", "r", "b", "n", "a", "c"]
}
```

| Campo | Regla |
|---|---|
| `name` | Obligatorio, `[a-z0-9-]+`. |
| `pieces` | Piezas nuevas, como máximo 20. Las seis estándar (`k q r b n p`) existen siempre con sus reglas especiales (enroque, paso doble, captura al paso, promoción) y no se pueden redefinir. |
| `pieces[].letter` | Una letra `a-z` en minúscula, distinta de las estándar y única. En FEN la mayúscula es la pieza blanca. |
| `pieces[].name` | Nombre visible, no vacío. |
| `pieces[].betza` | Movimiento en el subconjunto Betza descrito abajo. Es el único comportamiento de la pieza. |
| `pieces[].description` | Opcional; se muestra a los modelos. |
| `start_fen` | Posición inicial; pasa la misma validación que cualquier FEN (ver abajo). Se guarda normalizada: la exportación a Fairy-Stockfish escribe el FEN que devuelve `to_fen`. |
| `promotion` | Opcional, por defecto `q r b n`. No vacía, sin duplicados, en minúscula; cada letra es `q r b n` o una pieza nueva. `k` y `p` están prohibidas. |

Los campos desconocidos se rechazan.

### FEN

Formato estricto; lo inconsistente se rechaza, nunca se corrige:

- de cuatro a seis campos separados por exactamente un espacio, sin espacios al inicio ni al final, sin tabuladores ni saltos de línea; los contadores son opcionales y valen `0 1` si faltan;
- los contadores son solo dígitos, sin signo ni ceros a la izquierda (`0` sí vale; `+1`, `-1`, `01` y `00` no);
- en el tablero no hay dos dígitos seguidos (`44` es un error aunque sume 8);
- los derechos de enroque van en orden `KQkq`.

## Subconjunto Betza

Una pieza es uno o más **términos** seguidos. Cada término es un **átomo** precedido de sus modificadores en cualquier orden (`mfW` = `fmW`) y seguido de un alcance opcional. Como mucho un modificador de cada clase por término: una modalidad, una dirección y uno de `n`/`p`/`g`.

| Elemento | Admitido |
|---|---|
| Saltadores | `W` 1 ortogonal · `F` 1 diagonal · `D` 2 ortogonal · `N` 1+2 · `A` 2 diagonal · `H` 3 ortogonal · `C` 1+3 · `Z` 2+3 · `G` 3 diagonal |
| Abreviaturas | `K` = `WF` como movimiento (no da realeza) · `R` = `WW` · `B` = `FF` · `Q` = `RB` |
| Deslizadores | `R B Q`, y doblados solo `WW FF NN` (`NN` es el jinete nocturno) |
| Alcance | un dígito `1`–`7` justo después de `W F N R B Q`: `W3` = torre de alcance 3, `N2` = jinete nocturno de dos saltos |
| Modalidad | `m` solo mueve, `c` solo captura; sin ninguna, ambas |
| Dirección | sueltas `f b l r v s`; dobles `ff bb ll rr vv ss`; pares `fl fr fs bl br bs` (solo en ese orden). Sobre `K` y `Q`, solo sueltas |
| `n` | sin salto, solo sobre `N A Z D`, sin doblar ni dígito |
| `p`, `g` | saltador con apoyo, solo sobre `R` y `B`, sin dígito |

Excluido: `i`, `e`, `h`, `j`, `o`, los átomos `L` y `J` y todo lo multi-tramo de XBetza.

### Errores de carga

Cada error indica el carácter y su posición (índice de byte), salvo el de cadena vacía:

- cadena vacía;
- carácter fuera del subconjunto (`h`, `L`, `J`, `i`, espacios, …);
- modificador sin átomo detrás (`Wf`);
- dos modificadores de la misma clase en un término (`mcW`, `npR`, `lfW`: un par en otro orden cuenta como dos direcciones);
- modificador no admitido por el átomo (`nW`, `nNN`, `nN2`, `pQ`, `pR3`, `flK`, `ffQ`);
- dígito no admitido: `0`, `8`, `9`, dos dígitos, tras un átomo doblado o tras un átomo que no sea `W F N R B Q` (`W0`, `W12`, `WW3`, `K2`);
- átomo doblado distinto de `WW FF NN` (`DD`, `RR`, `KK`);
- dos términos que dan el mismo vector con modalidades que se solapan (`WR`, `NnN`, `RpR`; `mRcpR` sí vale);
- dos términos que el motor de referencia mezcla en vez de sumar (ver abajo); el error señala el primer término con el que aparece la mezcla.

### Combinaciones rechazadas

Fairy-Stockfish genera cada tipo de deslizador, saltador con apoyo y saltador sin salto sobre las direcciones de **todos** los términos de la misma modalidad, así que algunas combinaciones no significan la unión de sus términos. Se rechazan, solo entre términos cuyas modalidades se solapan (`mRcpR` y `mfpRcbR` valen):

- un deslizador y un saltador con apoyo, o un `p` y un `g`, sobre el mismo eje vertical, el mismo eje horizontal o cualquier diagonal: `fRbpR`, `lRrpR`, `fW3bpR`, `fpRbgR`, `frBflpB`, `lQfrgB`. En ejes distintos sí valen: `fRlpR`, `vRspR`, `fpRlgR`, `RpB`;
- `nD` con un saltador con apoyo ortogonal, o `nA` con uno diagonal, salvo que cubran exactamente las mismas direcciones (los saltadores con apoyo contados por tipo y eje): `fpRbnD`, `pRlnD`, `vpRfnD` y `gflBbrnA` fallan; `bpRbnD`, `pRnD`, `sgRsnD` y `vpRfnDbnD` valen. Con deslizadores (`RnD`, `fBbnA`) siempre valen;
- un jinete nocturno (`NN`, `N1`–`N7`) con `nN`: `fNNbnN`, `fN1bnN`.

Los saltadores normales (`W`, `D`, `K`…) no se mezclan con nada: `fWbpR` y `fDbpR` valen. Esta lista se midió con el binario de referencia sobre todas las parejas de términos con modalidad solapada, en unas 3 700 cadenas.

## Direcciones

Los vectores son (columnas, filas) vistos desde las blancas: adelante es hacia la fila 8 y la izquierda hacia la columna a. Las negras usan el patrón girado 180°: adelante es hacia la fila 1 y la izquierda hacia la columna h.

Tabla medida con la pieza en d4 sobre tablero vacío, para blancas:

| Dirección | `W` | `F` | `N` |
|---|---|---|---|
| ninguna | (0,±1) (±1,0) | (±1,±1) | (±1,±2) (±2,±1) |
| `f` | (0,1) | (−1,1) (1,1) | (−1,2) (1,2) |
| `b` | (0,−1) | (−1,−1) (1,−1) | (−1,−2) (1,−2) |
| `l` | (−1,0) | (−1,−1) (−1,1) | (−2,−1) (−2,1) |
| `r` | (1,0) | (1,−1) (1,1) | (2,−1) (2,1) |
| `v` | (0,±1) | las 4 | (±1,±2) |
| `s` | (±1,0) | las 4 | (±2,±1) |
| `ff bb ll rr vv ss` | igual que la suelta | igual que la suelta | igual que la suelta |
| `fl` | (−1,0) (0,1) | (−1,1) | (−2,1) |
| `fr` | (1,0) (0,1) | (1,1) | (2,1) |
| `fs` | (±1,0) (0,1) | (±1,1) | (±2,1) |
| `bl` | (−1,0) (0,−1) | (−1,−1) | (−2,−1) |
| `br` | (1,0) (0,−1) | (1,−1) | (2,−1) |
| `bs` | (±1,0) (0,−1) | (±1,−1) | (±2,−1) |

La misma regla vale para todos los átomos según la forma del vector:

- **Sueltas:** `f` toma los vectores que avanzan al menos tanto como se desplazan de lado; `l` los que van a la izquierda al menos tanto como avanzan o retroceden; `b` y `r` igual en sentido contrario; `v` = `f`+`b` y `s` = `l`+`r`. Por eso `fK` incluye las diagonales delanteras pero `fN` no incluye (±2,1).
- **Dobles:** iguales a la suelta (Fairy-Stockfish no aplica el sentido "estrecho" del Betza clásico).
- **Pares** `fl`…`bs`: en vectores ortogonales (`W D H R`) son la unión de las dos letras; en diagonales (`F A G B`), la intersección; en oblicuos (`N C Z`), los vectores laterales (más columnas que filas) de ese lado con la fila en el sentido de la primera letra.
- Sobre `K` y `Q` solo se admiten sueltas porque Fairy-Stockfish da a los pares un resultado que no es ni unión ni intersección (`flK` no incluye (0,1)).

## Sin salto, apoyo y alcance

- **`n`**: el salto se bloquea si hay cualquier pieza en las casillas de paso. `nN`: la casilla ortogonal contigua en el eje largo, (0,1) para (1,2). `nD` y `nA`: la casilla intermedia. `nZ`: dos casillas, un paso ortogonal y uno diagonal, (0,1) y (1,2) para (2,3).
- **`p`**: necesita exactamente una pieza de apoyo, de cualquier color, en la línea. Aterriza en cualquier casilla libre más allá del apoyo o en la siguiente pieza, que captura si es rival. Con `m` solo las casillas libres; con `c`, solo la captura.
- **`g`**: necesita exactamente una pieza de apoyo y aterriza solo en la casilla inmediatamente posterior, capturando si hay una pieza rival.
- **Alcance**: un deslizador se detiene en la primera pieza, que captura si es rival. `W3` llega a tres casillas; `NN` no tiene límite y `N2` se queda en dos saltos. En `N2` y `NN` solo bloquean las casillas de aterrizaje intermedias, no las que el caballo sobrevuela.

## Piezas de ejemplo

| Pieza | Betza | Movimiento |
|---|---|---|
| Arzobispo | `BN` | alfil o caballo |
| Canciller | `RN` | torre o caballo |
| Cañón (xiangqi) | `mRcpR` | mueve como torre; captura saltando exactamente una pieza |
| Saltamontes | `gRgB` | salta sobre una pieza en las ocho líneas y cae justo detrás |
| Jinete nocturno | `NN` | repite el salto de caballo en línea hasta topar con una pieza |
