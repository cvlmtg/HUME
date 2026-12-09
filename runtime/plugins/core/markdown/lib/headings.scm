;;; core:markdown — headings.scm. See docs/architecture.md's "Headings" decision.

(define md-headings/max-level (apply max md-preview/atx-levels))

(define (md-headings/marker level)
  (string-append (make-string level #\#) " "))

;;; `[start, end)` is the marker with the blanks after it, and `closing` the closing run's char pair, or #f.
(define-record-type <md-headings/atx>
  (md-headings/atx start end closing)
  md-headings/atx?
  (start md-headings/atx-start)
  (end md-headings/atx-end)
  (closing md-headings/atx-closing))

;;; `joins` are the char pairs that become one space when the heading's lines join into one.
(define-record-type <md-headings/setext>
  (md-headings/setext insert-at level underline-line underline-run joins)
  md-headings/setext?
  (insert-at md-headings/setext-insert-at)
  (level md-headings/setext-level)
  (underline-line md-headings/setext-underline-line)
  (underline-run md-headings/setext-underline-run)
  (joins md-headings/setext-joins))

(define-record-type <md-headings/facts>
  (md-headings/facts by-line skip-lines)
  md-headings/facts?
  (by-line md-headings/facts-by-line)
  (skip-lines md-headings/facts-skip-lines))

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
    (and (not (string-every md-preview/blank? text col)) (+ (car info) col))))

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
             [prefix-end (or (hashmap-ref/default prefix-ends line #f) (car here))])
        (cons (+ (car above) (string-length (string-trim-right (cdr above))))
              (+ (car here) (md-preview/skip-blanks (cdr here) (- prefix-end (car here)))))))
    (md-headings/setext
      (md-preview/heading-text-start start line-of line-info)
      (find (lambda (n) (char=? run-char (md-preview/setext-underline-char n))) md-preview/setext-levels)
      underline-line
      (cons (+ (car info) (car run)) (+ (car info) (cdr run)))
      (map join (iota (- underline-line (+ (line-of start) 1)) (+ (line-of start) 1))))))

;;; The facts the parse gives for `lines`, the ascending lines `ranges` cover.
(define (md-headings/tree-facts pane ranges lines line-of line-info)
  (let* ([lo (car lines)]
         [hi (+ (last lines) 1)]
         [skip-lines
           (fold (lambda (block marked)
                    (let ([span (md-preview/lines-of line-of (md-preview/capture-start block)
                                                     (md-preview/capture-end block))])
                      (fold (lambda (line marked) (hashmap-set marked line #t))
                             marked
                             (iota (- (min (cdr span) hi) (max (car span) lo)) (max (car span) lo)))))
                  (hashmap (make-default-comparator))
                  (map car (md-preview/captures pane "markdown" md-headings/skip-query ranges)))]
         [by-line (box (hashmap (make-default-comparator)))])
    (define (put! line heading)
      (unless (hashmap-contains? skip-lines line)
        (md-preview/box-insert! by-line line heading)))
    (for-each
      (lambda (match)
        (let* ([marker (cadr match)]
               [line (line-of (md-preview/capture-start marker))])
          (put! line (md-headings/atx-of marker (line-info line)))))
      (md-preview/captures pane "markdown" md-headings/atx-query ranges))
    (let-values ([(continuations headings)
                  (partition (lambda (match) (equal? (car (cadr match)) "continuation"))
                             (md-preview/captures pane "markdown" md-headings/setext-query ranges))])
      (let ([prefix-ends (fold (lambda (match ends)
                                  (let ([prefix (cadr match)])
                                    (hashmap-set ends (line-of (md-preview/capture-start prefix))
                                                 (md-preview/capture-end prefix))))
                                (hashmap (make-default-comparator))
                                continuations)])
        (for-each
          (lambda (match)
            (let* ([line (line-of (md-preview/capture-start (car match)))]
                   [setext (md-headings/setext-of match prefix-ends line-of line-info)])
              (for-each (lambda (l) (put! l setext))
                        (iota (- (+ (md-headings/setext-underline-line setext) 1) line) line))))
          headings)))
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
    (let loop ([lines lines] [done-underlines (hashmap (make-default-comparator))] [edits '()])
      (if (null? lines)
          edits
          (let* ([line (car lines)]
                 [heading (hashmap-ref/default by-line line #f)])
            (cond
              [(hashmap-contains? skip-lines line) (loop (cdr lines) done-underlines edits)]
              [(and heading (md-headings/setext? heading))
               (let ([underline (md-headings/setext-underline-line heading)])
                 (if (hashmap-contains? done-underlines underline)
                     (loop (cdr lines) done-underlines edits)
                     (loop (cdr lines) (hashmap-set done-underlines underline #t)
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
           [at-primary (find (lambda (line) (hashmap-contains? (md-headings/facts-by-line facts) line))
                              (iota (- (cdr primary-span) (car primary-span)) (car primary-span)))]
           [target (if (= level 0)
                       (if at-primary 0 1)
                       (min level md-headings/max-level))])
      (edit-text! pane (md-headings/edits lines facts target line-info)))))
