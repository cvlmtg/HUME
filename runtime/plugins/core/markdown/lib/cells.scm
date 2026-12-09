;;; core:markdown — cells.scm. See docs/tables.md.

;;; Split a row as `md-lists/container-of` and `md-cells/pipes` read it. See docs/tables.md's "The text of a row".
(define md-cells/prefix-pattern "^(?:[ \\t]|>|[-+*][ \\t]|[0-9]{1,9}[.)][ \\t])+")
(define md-cells/run-pattern "(?:\\\\.|[^|\\n])+")
(define md-cells/inner-pattern (string-append md-cells/prefix-pattern "|" md-cells/run-pattern))
(define md-cells/around-pattern
  (string-append md-cells/prefix-pattern "|\\|(?:\\\\.|[^|\\n])*|" md-cells/run-pattern))

;;; The columns of the unescaped pipes in `text` from `col` on.
(define (md-cells/pipes text col)
  (let loop ([col col] [pipes '()])
    (cond
      [(>= col (string-length text)) (reverse pipes)]
      [(char=? (string-ref text col) #\\) (loop (+ col 2) pipes)]
      [(char=? (string-ref text col) #\|) (loop (+ col 1) (cons col pipes))]
      [else (loop (+ col 1) pipes)])))

(define-record-type <md-cells/cell>
  (md-cells/cell pipe-before text-start text-end)
  md-cells/cell?
  (pipe-before md-cells/cell-pipe-before)
  (text-start md-cells/cell-text-start)
  (text-end md-cells/cell-text-end))

(define (md-cells/around-start cell) (or (md-cells/cell-pipe-before cell) (md-cells/cell-text-start cell)))

(define (md-cells/empty? cell) (= (md-cells/cell-text-start cell) (md-cells/cell-text-end cell)))

(define (md-cells/delimiter-text? text)
  (let* ([from (md-preview/skip-blanks text 0)]
         [from (if (and (< from (string-length text)) (char=? (string-ref text from) #\:)) (+ from 1) from)]
         [dashes (md-preview/skip-while text from (lambda (c) (char=? c #\-)))]
         [after (if (and (< dashes (string-length text)) (char=? (string-ref text dashes) #\:)) (+ dashes 1) dashes)])
    (and (> dashes from) (md-preview/blank-from? text after))))

;;; A table row, its cells' fields being columns of its line.
(define-record-type <md-cells/row>
  (md-cells/row cells delimiter?)
  md-cells/row?
  (cells md-cells/row-cells)
  (delimiter? md-cells/row-delimiter?))

;;; The row `text` holds, or `#f` for a line with no unescaped pipe.
(define (md-cells/parse-row text)
  (let* ([prefix (md-lists/prefix-end text)]
         [pipes (md-cells/pipes text prefix)])
    (and (pair? pipes)
         (let* ([closer? (md-preview/blank-from? text (+ (last pipes) 1))]
                [bounds (if closer? pipes (append pipes (list (string-length text))))]
                [opened (map (lambda (pipe end) (md-cells/cell pipe (+ pipe 1) end))
                             (take bounds (- (length bounds) 1))
                             (cdr bounds))]
                [cells (if (= (car pipes) prefix)
                           opened
                           (cons (md-cells/cell #f prefix (car pipes)) opened))])
           (md-cells/row cells
                         (and (pair? cells)
                              (md-preview/all? (lambda (cell)
                                                 (md-cells/delimiter-text?
                                                   (substring text
                                                              (md-cells/cell-text-start cell)
                                                              (md-cells/cell-text-end cell))))
                                               cells)))))))

;;; The index of `row`'s cell at column `col`, or `#f`. See docs/tables.md's "The cell under an offset".
(define (md-cells/index-at row col)
  (let loop ([cells (md-cells/row-cells row)] [i 0])
    (cond
      [(null? cells) #f]
      [(or (null? (cdr cells)) (<= col (md-cells/cell-text-end (car cells)))) i]
      [else (loop (cdr cells) (+ i 1))])))

(define-record-type <md-cells/table>
  (md-cells/table header delimiter last)
  md-cells/table?
  (header md-cells/table-header)
  (delimiter md-cells/table-delimiter)
  (last md-cells/table-last))

(define (md-cells/table-lines table)
  (iota (- (+ (md-cells/table-last table) 1) (md-cells/table-header table)) (md-cells/table-header table)))

;;; The header and body lines of `table`.
(define (md-cells/table-rows table)
  (filter (lambda (line) (not (= line (md-cells/table-delimiter table)))) (md-cells/table-lines table)))

;;; The table that holds `line`, or `#f`. See docs/tables.md's "Tables".
(define (md-cells/table-at row-at line)
  (and (row-at line)
       (let* ([top (let up ([l line]) (if (row-at (- l 1)) (up (- l 1)) l))]
              [bottom (let down ([l line]) (if (row-at (+ l 1)) (down (+ l 1)) l))]
              [delimiter (find (lambda (l) (md-cells/row-delimiter? (row-at l))) (iota (- (+ bottom 1) (+ top 1)) (+ top 1)))])
         (and delimiter
              (>= line (- delimiter 1))
              (md-cells/table (- delimiter 1) delimiter bottom)))))
