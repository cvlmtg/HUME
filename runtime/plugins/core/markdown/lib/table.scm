;;; core:markdown — table.scm. See docs/elements.md.

(define md-preview/table-scope "punctuation.special")

;;; A cell's `(start . end)` chars, its trailing whitespace left out; `info` is its line's.
(define (md-preview/cell-span cell info)
  (let ([line-start (car info)]
        [text (cdr info)]
        [start (md-preview/capture-start cell)])
    (let loop ([end (md-preview/capture-end cell)])
      (if (and (> end start) (char-whitespace? (string-ref text (- end line-start 1))))
          (loop (- end 1))
          (cons start end)))))

;;; A cell's `[start, end)` chars and the width its shown text takes.
(define-record-type <md-preview/measured>
  (md-preview/measured start end width)
  md-preview/measured?
  (start md-preview/measured-start)
  (end md-preview/measured-end)
  (width md-preview/measured-width))

(define (md-preview/measure-row row cells conceals line-of line-info)
  (let* ([info (md-preview/capture-line row line-of line-info)]
         [slice (md-preview/line-slicer info)]
         [spans (map (lambda (c) (md-preview/cell-span c info)) cells)]
         [owned (md-preview/bucket (map (lambda (s) (cons (car s) (- (cdr s) 1))) spans)
                                   conceals
                                   md-preview/conceal-start)])
    (cons row
          (map (lambda (s cs) (md-preview/measured (car s) (cdr s) (string-width (md-preview/shown-text s cs slice))))
               spans
               owned))))

(define (md-preview/alignment cell line-of line-info)
  (let* ([text (md-preview/line-slice (md-preview/capture-start cell) (md-preview/capture-end cell)
                                      line-of line-info)]
         [left? (string-prefix? ":" text)]
         [right? (string-suffix? ":" text)])
    (cond
      [(and left? right?) 'center]
      [right? 'right]
      [else 'left])))

(define (md-preview/pads alignment extra)
  (cond
    [(eq? alignment 'right) (cons extra 0)]
    [(eq? alignment 'center) (let ([before (quotient extra 2)]) (cons before (- extra before)))]
    [else (cons 0 extra)]))

(define (md-preview/columns widths alignments)
  (if (null? widths)
      '()
      (cons (cons (car widths) (if (null? alignments) 'left (car alignments)))
            (md-preview/columns (cdr widths) (if (null? alignments) '() (cdr alignments))))))

(define (md-preview/widen widths row-widths)
  (cond
    [(null? widths) row-widths]
    [(null? row-widths) widths]
    [else (cons (max (car widths) (car row-widths))
                (md-preview/widen (cdr widths) (cdr row-widths)))]))

(define (md-preview/rule left middle right widths)
  (string-append left
                 (string-join (map (lambda (w) (make-string (+ w 2) #\─)) widths) middle)
                 right))

(define (md-preview/table-conceal start end text reveal)
  (md-preview/conceal start end text md-preview/table-scope reveal))

(define (md-preview/row-conceals row cells columns reveal out)
  (let loop ([from (md-preview/capture-start row)] [cells cells] [columns columns] [lead ""] [out out])
    (if (null? cells)
        (cons (md-preview/table-conceal
                from (md-preview/capture-end row)
                (string-append lead "│"
                               (apply string-append
                                      (map (lambda (column)
                                             (string-append " " (make-string (car column) #\space) " │"))
                                           columns)))
                reveal)
              out)
        (let* ([cell (car cells)]
               [column (car columns)]
               [pads (md-preview/pads (cdr column) (- (car column) (md-preview/measured-width cell)))])
          (loop (md-preview/measured-end cell)
                (cdr cells)
                (cdr columns)
                (string-append (make-string (cdr pads) #\space) " ")
                (cons (md-preview/table-conceal from (md-preview/measured-start cell)
                                                (string-append lead "│ " (make-string (car pads) #\space))
                                                reveal)
                      out))))))

(define-record-type <md-preview/table-layout>
  (md-preview/table-layout reveal widths indent conceals)
  md-preview/table-layout?
  (reveal md-preview/table-layout-reveal)
  (widths md-preview/table-layout-widths)
  (indent md-preview/table-layout-indent)
  (conceals md-preview/table-layout-conceals))

(define (md-preview/layout table reveal rows delimiters conceals line-of line-info)
  (let* ([measured (map (lambda (r cs) (md-preview/measure-row (car r) (cdr r) cs line-of line-info))
                        rows
                        (md-preview/bucket (map (lambda (r) (md-preview/extent (car r))) rows)
                                           conceals
                                           md-preview/conceal-start))]
         [alignments (append-map (lambda (d)
                                   (map (lambda (c) (md-preview/alignment c line-of line-info)) (cdr d)))
                                 delimiters)]
         [widths (fold (lambda (r widths)
                          (md-preview/widen widths (map md-preview/measured-width (cdr r))))
                        (map (lambda (_) 0) alignments)
                        measured)]
         [line-start (car (line-info (hashmap-ref reveal 'start-line)))]
         [indent (make-string
                   (string-width (md-preview/line-slice line-start (md-preview/capture-start table)
                                                        line-of line-info))
                   #\space)]
         [columns (md-preview/columns widths alignments)]
         [rules (map (lambda (d)
                       (md-preview/table-conceal (md-preview/capture-start (car d))
                                                 (md-preview/capture-end (car d))
                                                 (md-preview/rule "├" "┼" "┤" widths)
                                                 reveal))
                     delimiters)])
    (md-preview/table-layout
     reveal widths indent
     (let loop ([rows measured] [rules rules] [out '()])
       (cond
         [(and (pair? rules)
               (or (null? rows)
                   (< (md-preview/conceal-start (car rules)) (md-preview/capture-start (car (car rows))))))
          (loop rows (cdr rules) (cons (car rules) out))]
         [(pair? rows)
          (loop (cdr rows)
                rules
                (md-preview/row-conceals (car (car rows)) (cdr (car rows)) columns reveal out))]
         [else (reverse out)])))))

(define (md-preview/empty-line? line line-info)
  (string-null? (cdr (line-info line))))

(define (md-preview/edge layout line left middle right line-info)
  (if line
      (let ([at (car (line-info line))])
        (list (md-preview/table-conceal
                at at
                (string-append (md-preview/table-layout-indent layout)
                               (md-preview/rule left middle right (md-preview/table-layout-widths layout)))
                (md-preview/table-layout-reveal layout))))
      '()))

(define (md-preview/in-ranges? line ranges)
  (find (lambda (r) (and (<= (hashmap-ref r 'start-line) line) (< line (hashmap-ref r 'end-line)))) ranges))

;;; Each layout's conceals between the edges drawn above and below it, in position order.
(define (md-preview/framed layouts ranges line-info line-count)
  (let* ([bottoms (map (lambda (t)
                         (let ([below (hashmap-ref (md-preview/table-layout-reveal t) 'end-line)])
                           (and (< below line-count) (md-preview/empty-line? below line-info) below)))
                       layouts)]
         [tops (map (lambda (t)
                      (let ([above (- (hashmap-ref (md-preview/table-layout-reveal t) 'start-line) 1)])
                        (and (or (= above 0) (md-preview/in-ranges? (- above 1) ranges))
                             (md-preview/empty-line? above line-info)
                             (not (member above bottoms))
                             above)))
                    layouts)])
    (append-map (lambda (t top bottom)
                  (append (md-preview/edge t top "┌" "┬" "┐" line-info)
                          (md-preview/table-layout-conceals t)
                          (md-preview/edge t bottom "└" "┴" "┘" line-info)))
                layouts tops bottoms)))

(define (md-preview/table-elements runs spans reveals inline ranges line-of line-info line-count)
  (if (null? runs)
      '()
      (let* ([layouts (map (lambda (run reveal conceals)
                             (let-values ([(rows delimiters)
                                           (partition (lambda (row) (equal? (car (car row)) "table-row"))
                                                      (md-preview/runs (cdr run)))])
                               (let ([cells (lambda (rows)
                                              (map (lambda (row) (cons (car row) (md-preview/children row)))
                                                   rows))])
                                 (md-preview/layout (car run) reveal (cells rows) (cells delimiters)
                                                    conceals line-of line-info))))
                           runs
                           reveals
                           (md-preview/bucket spans inline md-preview/conceal-start))])
        (md-preview/framed layouts ranges line-info line-count))))
