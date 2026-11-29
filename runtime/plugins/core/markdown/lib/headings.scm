;;; core:markdown — headings.scm. See docs/architecture.md's "Headings" decision.

(require "queries.scm")
(require "lists.scm")
(require "render.scm")
(require "state.scm")

(provide md-headings/set!)

(define md-headings/max-level (apply max md-preview/atx-levels))

(define (md-headings/marker level)
  (string-append (make-string level #\#) " "))

;;; `[start, end)` is the marker with the blanks after it, and `closing` the closing run's char pair, or #f.
(struct md-headings/atx (start end closing))

;;; `joins` are the char pairs that become one space when the heading's lines join into one.
(struct md-headings/setext (insert-at level underline-line underline-run joins))

(struct md-headings/facts (by-line skip-lines))

(define (md-headings/atx-of marker info)
  (let* ([start (car info)]
         [text (cdr info)]
         [open-end (md-preview/skip-blanks text (md-preview/end-col marker start text))]
         [closing (md-headings/closing-cols text open-end)])
    (md-headings/atx (+ start (md-preview/text-col marker start text))
                     (+ start open-end)
                     (and closing (cons (+ start (car closing)) (+ start (cdr closing)))))))

;;; The char past `info`'s container prefix, or #f on a blank line.
(define (md-headings/content-start info)
  (let* ([text (cdr info)]
         [col (md-lists/prefix-end text)])
    (and (not (md-preview/blank-from? text col)) (+ (car info) col))))

;;; `prefix-ends` maps each continuation line to the char its `block_continuation` ends at.
(define (md-headings/setext-of match prefix-ends line-of line-info)
  (let* ([start (md-preview/capture-start (car match))]
         [underline (cadr match)]
         [underline-line (line-of (md-preview/capture-start underline))]
         [info (line-info underline-line)]
         [run (md-preview/underline-run underline info)]
         [run-char (string-ref (cdr info) (car run))])
    (define (join line)
      (let* ([above (line-info (- line 1))]
             [here (line-info line)]
             [prefix-end (or (hash-try-get prefix-ends line) (car here))])
        (cons (+ (car above) (string-length (trim-end (cdr above))))
              (+ (car here) (md-preview/skip-blanks (cdr here) (- prefix-end (car here)))))))
    (md-headings/setext
      (md-preview/heading-text-start start line-of line-info)
      (findf (lambda (n) (char=? run-char (md-preview/setext-underline-char n))) md-preview/setext-levels)
      underline-line
      (cons (+ (car info) (car run)) (+ (car info) (cdr run)))
      (map join (range (+ (line-of start) 1) underline-line)))))

;;; The facts the parse gives for `lines`, the ascending lines `ranges` cover.
(define (md-headings/tree-facts pane ranges lines line-of line-info)
  (let* ([lo (car lines)]
         [hi (+ (last lines) 1)]
         [skip-lines
           (foldl (lambda (block marked)
                    (let ([span (md-preview/lines-of line-of (md-preview/capture-start block)
                                                     (md-preview/capture-end block))])
                      (foldl (lambda (line marked) (hash-insert marked line #t))
                             marked
                             (range (max (car span) lo) (min (cdr span) hi)))))
                  (hash)
                  (map car (md-preview/captures pane "markdown" md-headings/skip-query ranges)))]
         [by-line (box (hash))])
    (define (put! line heading)
      (unless (hash-contains? skip-lines line)
        (md-preview/box-insert! by-line line heading)))
    (for-each
      (lambda (match)
        (let* ([marker (cadr match)]
               [line (line-of (md-preview/capture-start marker))])
          (put! line (md-headings/atx-of marker (line-info line)))))
      (md-preview/captures pane "markdown" md-headings/atx-query ranges))
    (let* ([matches (md-preview/captures pane "markdown" md-headings/setext-query ranges)]
           [continuation? (lambda (match) (equal? (car (cadr match)) "continuation"))]
           [prefix-ends (foldl (lambda (match ends)
                                 (let ([prefix (cadr match)])
                                   (hash-insert ends (line-of (md-preview/capture-start prefix))
                                                (md-preview/capture-end prefix))))
                               (hash)
                               (filter continuation? matches))])
      (for-each
        (lambda (match)
          (let* ([line (line-of (md-preview/capture-start (car match)))]
                 [setext (md-headings/setext-of match prefix-ends line-of line-info)])
            (for-each (lambda (l) (put! l setext))
                      (range line (+ (md-headings/setext-underline-line setext) 1)))))
        (filter (lambda (match) (not (continuation? match))) matches)))
    (md-headings/facts (unbox by-line) skip-lines)))

;;; The edit that deletes line `line`, its break included.
(define (md-headings/delete-line line-info line)
  (let* ([info (line-info line)]
         [from (car info)])
    (md-preview/edit from (+ from (string-length (cdr info)) 1) "")))

;;; The edits that make `heading` a level-`target` heading, or body text at 0.
(define (md-headings/heading-edits heading target line-info)
  (if (md-headings/atx? heading)
      (let ([closing (md-headings/atx-closing heading)]
            [marker (md-preview/edit (md-headings/atx-start heading) (md-headings/atx-end heading)
                                     (if (= target 0) "" (md-headings/marker target)))])
        (if (and closing (= target 0))
            (list marker (md-preview/edit (car closing) (cdr closing) ""))
            (list marker)))
      (let ([underline (md-headings/delete-line line-info (md-headings/setext-underline-line heading))]
            [run (md-headings/setext-underline-run heading)])
        (cond
          [(= target 0) (list underline)]
          [(= target (md-headings/setext-level heading)) '()]
          [(member target md-preview/setext-levels)
           (list (md-preview/edit (car run) (cdr run)
                                  (make-string (- (cdr run) (car run))
                                               (md-preview/setext-underline-char target))))]
          [else
           (cons (md-preview/insert (md-headings/setext-insert-at heading) (md-headings/marker target))
                 (append (map (lambda (j) (md-preview/edit (car j) (cdr j) " "))
                              (md-headings/setext-joins heading))
                         (list underline)))]))))

;;; The edits that make each of `lines` a level-`target` heading, or body text at 0.
(define (md-headings/edits lines facts target line-info)
  (let ([by-line (md-headings/facts-by-line facts)]
        [skip-lines (md-headings/facts-skip-lines facts)])
    (let loop ([lines lines] [done-underlines (hash)] [edits '()])
      (if (null? lines)
          edits
          (let* ([line (car lines)]
                 [heading (hash-try-get by-line line)])
            (cond
              [(hash-contains? skip-lines line) (loop (cdr lines) done-underlines edits)]
              [(and heading (md-headings/setext? heading))
               (let ([underline (md-headings/setext-underline-line heading)])
                 (if (hash-contains? done-underlines underline)
                     (loop (cdr lines) done-underlines edits)
                     (loop (cdr lines) (hash-insert done-underlines underline #t)
                           (append (md-headings/heading-edits heading target line-info) edits))))]
              [heading
               (loop (cdr lines) done-underlines
                     (append (md-headings/heading-edits heading target line-info) edits))]
              [else
               (let ([start (and (> target 0) (md-headings/content-start (line-info line)))])
                 (loop (cdr lines) done-underlines
                       (if start (cons (md-preview/insert start (md-headings/marker target)) edits) edits)))]))))))

(define (md-headings/set! pane level)
  (when (md-preview/tree-ready? pane "headings" '("markdown"))
    (let* ([sels (buffer-selections pane)]
           [primary (call! "stdlib/primary-selection" sels)]
           [reader (md-preview/line-reader pane)]
           [line-of (md-preview/lines-line-of reader)]
           [line-info (md-preview/lines-info reader)]
           [spans (map (lambda (sel) (md-preview/selection-span line-of sel)) sels)]
           [lines (md-preview/span-lines spans)]
           [facts (md-headings/tree-facts pane (map md-preview/span-range spans) lines line-of line-info)]
           [primary-span (md-preview/selection-span line-of primary)]
           [at-primary (findf (lambda (line) (hash-contains? (md-headings/facts-by-line facts) line))
                              (range (car primary-span) (cdr primary-span)))]
           [target (if (= level 0)
                       (if at-primary 0 1)
                       (min level md-headings/max-level))])
      (edit-text! pane (md-headings/edits lines facts target line-info)))))
