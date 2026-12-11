;;; core:markdown — lists.scm. See docs/lists.md.

(define (md-lists/past-bars bars text)
  (md-preview/skip-blanks text (+ (apply max bars) 1)))

;;; Whether `text`'s container prefix holds more than blanks.
(define (md-lists/may-start-prefix? text)
  (> (md-lists/prefix-end text) (md-preview/skip-blanks text 0)))

;;; See docs/lists.md's "Prefixes".
(define-record-type <md-lists/item>
  (md-lists/item start text markers bars marker task prefix-end)
  md-lists/item?
  (start md-lists/item-start)
  (text md-lists/item-text)
  (markers md-lists/item-markers)
  (bars md-lists/item-bars)
  (marker md-lists/item-marker)
  (task md-lists/item-task)
  (prefix-end md-lists/item-prefix-end))

;;; See docs/lists.md's "Prefixes".
(define (md-lists/line-item info marked quote-prefixes)
  (let* ([start (car info)]
         [text (cdr info)]
         [marked (map (lambda (m) (cons (md-preview/marker (car m) start text) (cdr m))) marked)]
         [bars (fold (lambda (c tail) (md-preview/quote-cols c start text tail))
                      '()
                      (reverse quote-prefixes))]
         [markers (map car marked)])
    (cond
      [(pair? marked)
       (let* ([last-marked (last marked)]
              [marker (car last-marked)]
              [task (md-preview/task-box marker (cdr last-marked) start text)]
              [after (md-preview/end-col (or task marker) start text)]
              [inner (filter (lambda (col) (>= col after)) bars)])
         (if (pair? inner)
             (md-lists/item start text markers bars #f #f (md-lists/past-bars inner text))
             (md-lists/item start text markers bars marker task
                            (md-preview/skip-blanks text after))))]
      [(pair? bars) (md-lists/item start text markers bars #f #f (md-lists/past-bars bars text))]
      [else #f])))

;;; Per line of `lines`, ascending with repeats allowed, its item or `#f`.
(define (md-lists/items lines groups line-info)
  (let* ([unique (list-delete-neighbor-dups equal? lines)]
         [infos (map line-info unique)]
         [spans (map (lambda (info) (cons (car info) (md-preview/line-end info))) infos)]
         [marked (list-sort (lambda (a b) (md-preview/capture-before? (car a) (car b))) (map (lambda (run) (cons (car run) (md-preview/child run)))
                            (append (md-preview/runs-of groups "bullet") (md-preview/runs-of groups "ordered"))))]
         [items (map md-lists/line-item
                     infos
                     (md-preview/bucket spans marked (lambda (m) (md-preview/capture-start (car m))))
                     (md-preview/bucket spans (md-preview/captured groups "quote-prefix")
                                        md-preview/capture-start))])
    (let loop ([lines lines] [unique unique] [items items] [out '()])
      (cond
        [(null? lines) (reverse out)]
        [(= (car lines) (car unique)) (loop (cdr lines) unique items (cons (car items) out))]
        [else (loop lines (cdr unique) (cdr items) out)]))))

(define (md-lists/past-prefix? item head)
  (>= (- head (md-lists/item-start item)) (md-lists/item-prefix-end item)))

(define (md-lists/empty? item)
  (= (md-lists/item-prefix-end item) (string-length (md-lists/item-text item))))

;;; See docs/lists.md's "Prefixes".
(define (md-lists/next-prefix item number)
  (let* ([text (md-lists/item-text item)]
         [start (md-lists/item-start item)]
         [marker (md-lists/item-marker item)]
         [task (md-lists/item-task item)])
    (define (part capture)
      (let ([from (md-preview/start-col capture start)])
        (cond
          [(equal? capture task) (cons (md-preview/end-col task start text) "[ ]")]
          [(equal? capture marker)
           (let ([to (md-preview/skip-while text from (lambda (c) (not (md-preview/blank? c))))])
             (cons to (if number
                          (string-append (number->string number) (substring text (- to 1) to))
                          (substring text from to))))]
          [else
           (let ([to (md-preview/end-col capture start text)])
             (cons to (make-string (- to from) #\space)))])))
    (let loop ([col 0]
               [captures (if task (append (md-lists/item-markers item) (list task)) (md-lists/item-markers item))]
               [parts '()])
      (if (null? captures)
          (string-concatenate-reverse (cons (substring text col (md-lists/item-prefix-end item)) parts))
          (let ([next (part (car captures))])
            (loop (car next)
                  (cdr captures)
                  (cons (cdr next)
                        (cons (substring text col (md-preview/start-col (car captures) start)) parts))))))))

;;; See docs/lists.md's "Ending a list".
(define (md-lists/kept-col item)
  (let ([text (md-lists/item-text item)]
        [markers (md-lists/item-markers item)]
        [bars (md-lists/item-bars item)])
    (if (pair? markers)
        (let* ([cut (md-preview/start-col (car markers) (md-lists/item-start item))]
               [before (filter (lambda (col) (< col cut)) bars)])
          (if (null? before)
              0
              (let ([bar (apply max before)])
                (if (and (< (+ bar 1) cut) (md-preview/blank? (string-ref text (+ bar 1))))
                    (+ bar 2)
                    (+ bar 1)))))
        (apply max bars))))

(define (md-lists/ended-edit item)
  (let ([start (md-lists/item-start item)])
    (md-preview/edit (+ start (md-lists/kept-col item)) (+ start (md-lists/item-prefix-end item)) "")))

;; ── Renumbering ───────────────────────────────────────────────────────────────

;;; `start` is the number a `'start` event gives its marker, `#f` for any other kind.
(define-record-type <md-lists/event>
  (md-lists/event marker kind start)
  md-lists/event?
  (marker md-lists/event-marker)
  (kind md-lists/event-kind)
  (start md-lists/event-start))

;;; An ordered marker of a list, `width` being its number's digit count.
(define-record-type <md-lists/numbered>
  (md-lists/numbered capture line col text-col number width delimiter)
  md-lists/numbered?
  (capture md-lists/numbered-capture)
  (line md-lists/numbered-line)
  (col md-lists/numbered-col)
  (text-col md-lists/numbered-text-col)
  (number md-lists/numbered-number)
  (width md-lists/numbered-width)
  (delimiter md-lists/numbered-delimiter))

;;; An ordered list, `base` being its parent item's text column, 0 with none.
(define-record-type <md-lists/numbered-list>
  (md-lists/numbered-list base items)
  md-lists/numbered-list?
  (base md-lists/numbered-list-base)
  (items md-lists/numbered-list-items))

;;; The column where the text of `marker`'s item starts, on the line `text` starting at `start`.
(define (md-lists/text-col marker start text)
  (md-preview/skip-blanks text (md-preview/end-col marker start text)))

(define (md-lists/numbered-start n) (md-preview/capture-start (md-lists/numbered-capture n)))

;;; `(read-lines start end)` gives lines `[start, end)` as `(start-char . texts)`. See docs/lists.md's "Renumbering".
(define (md-lists/numbered-lists groups line-of read-lines)
  (define parents
    (fold (lambda (run parents)
             (fold (lambda (nested parents) (hashmap-set parents (md-preview/capture-start nested) (car run)))
                    parents
                    (md-preview/children run)))
           (hash)
           (md-preview/runs-of groups "list-parent")))
  (define (numbered-list run)
    (let* ([captures (md-preview/children run)]
           [parent (hashmap-ref/default parents (md-preview/capture-start (car run)) #f)]
           [first-line (line-of (md-preview/capture-start (or parent (car captures))))]
           [read (read-lines first-line (+ (line-of (md-preview/capture-start (last captures))) 1))])
      (md-lists/numbered-list
        (if parent (md-lists/text-col parent (car read) (cadr read)) 0)
        (let loop ([captures captures] [line first-line] [start (car read)] [texts (cdr read)] [out '()])
          (if (null? captures)
              (reverse out)
              (let ([next-start (+ start (string-length (car texts)) 1)]
                    [capture (car captures)])
                (if (>= (md-preview/capture-start capture) next-start)
                    (loop captures (+ line 1) next-start (cdr texts) out)
                    (let* ([text (car texts)]
                           [capture (md-preview/marker capture start text)]
                           [col (md-preview/start-col capture start)]
                           [end (md-preview/skip-while text col md-preview/digit?)])
                      (loop (cdr captures) line start texts
                            (cons (md-lists/numbered capture line col (md-lists/text-col capture start text)
                                                     (string->number (substring text col end))
                                                     (- end col) (string-ref text end))
                                  out))))))))))
  (map numbered-list (md-preview/runs-of groups "list")))

;;; See docs/lists.md's "Renumbering".
(define (md-lists/renumber lists events)
  (let* ([indexed (map cons (iota (length events)) events)]
         [marker-of (lambda (e) (md-lists/event-marker (cdr e)))]
         [numbered (filter (lambda (e) (let ([m (marker-of e)]) (and m (equal? (car m) "ordered"))))
                           indexed)]
         [kind-of (lambda (e) (md-lists/event-kind (cdr e)))]
         [start-of (lambda (e) (md-lists/event-start (cdr e)))]
         [at-marker (md-preview/group-by (lambda (e) (md-preview/capture-start (marker-of e))) numbered)]
         [numbers (box (hash))]
         [edits (box '())])
    (define number md-lists/numbered-number)
    (define (events-at n) (or (hashmap-ref/default at-marker (md-lists/numbered-start n) #f) '()))
    (define (of-kind at k) (if (null? at) '() (filter (lambda (e) (eq? (kind-of e) k)) at)))
    (define (placed? at) (or (pair? (of-kind at 'anchor)) (pair? (of-kind at 'moved))))
    (define (uniform items)
      (let loop ([items items] [same #f] [count 0])
        (cond
          [(null? items) (and (>= count 2) same)]
          [(placed? (events-at (car items))) (loop (cdr items) same count)]
          [else (let ([n (number (car items))])
                  (and (or (not same) (= n same))
                       (loop (cdr items) n (+ count 1))))])))
    (define (assign! es counter)
      (fold (lambda (e n)
               (md-preview/box-insert! numbers (car e) n)
               (+ n 1))
             counter
             es))
    (define (renumber! n counter)
      (unless (= counter (number n))
        (let ([s (md-lists/numbered-start n)])
          (set-box! edits
                    (cons (md-preview/edit s (+ s (md-lists/numbered-width n)) (number->string counter))
                          (unbox edits))))))
    (for-each
      (lambda (items)
        (let ([same (uniform items)])
          (if same
              (for-each (lambda (n)
                          (let ([at (events-at n)])
                            (when (pair? (of-kind at 'moved)) (renumber! n same))
                            (for-each (lambda (e) (md-preview/box-insert! numbers (car e) same))
                                      (append (of-kind at 'before) (of-kind at 'after)))))
                        items)
              (let walk ([items items] [counter #f] [prev #f])
                (unless (null? items)
                  (let* ([n (car items)]
                         [at (events-at n)]
                         [befores (of-kind at 'before)]
                         [starts (of-kind at 'start)]
                         [afters (of-kind at 'after)]
                         [counter (if (pair? befores) (assign! befores (or counter (number n))) counter)]
                         [counter (cond
                                    [(pair? (of-kind at 'anchor)) (+ (number n) 1)]
                                    [(pair? (of-kind at 'moved))
                                     (let ([moved (or counter (if prev (+ (number prev) 1) 1))])
                                       (renumber! n moved)
                                       (+ moved 1))]
                                    [(pair? starts)
                                     (let ([start (start-of (car starts))]) (renumber! n start) (+ start 1))]
                                    [counter (renumber! n counter) (+ counter 1)]
                                    [(pair? (of-kind at 'resume)) (+ (number n) 1)]
                                    [else #f])]
                         [counter (if (pair? afters) (assign! afters (or counter (+ (number n) 1))) counter)])
                    (walk (cdr items) counter n)))))))
      (filter (lambda (items) (find (lambda (n) (hashmap-contains? at-marker (md-lists/numbered-start n))) items))
              (map md-lists/numbered-list-items lists)))
    (cons (unbox edits)
          (map (lambda (e) (hashmap-ref/default (unbox numbers) (car e) #f)) indexed))))

;;; An ordered marker a line's text holds, `delimiter` being `#\.` or `#\)`.
(define-record-type <md-lists/line-marker>
  (md-lists/line-marker col number delimiter)
  md-lists/line-marker?
  (col md-lists/line-marker-col)
  (number md-lists/line-marker-number)
  (delimiter md-lists/line-marker-delimiter))

;;; A line's container prefix: the column it ends at, and the ordered markers in it.
(define-record-type <md-lists/container>
  (md-lists/container end markers)
  md-lists/container?
  (end md-lists/container-end)
  (markers md-lists/container-markers))

;;; `text`'s container prefix. See docs/tables.md's "The text of a row".
(define (md-lists/container-of text)
  (let ([len (string-length text)])
    (define (ends? col) (or (= col len) (md-preview/blank? (string-ref text col))))
    (let loop ([col 0] [out '()])
      (let ([col (md-preview/skip-while text col (lambda (c) (or (md-preview/blank? c) (char=? c #\>))))])
        (define (done) (md-lists/container col (reverse out)))
        (if (= col len)
            (done)
            (let* ([c (string-ref text col)]
                   [end (md-preview/skip-while text col md-preview/digit?)])
              (cond
                [(or (char=? c #\-) (char=? c #\*) (char=? c #\+))
                 (if (ends? (+ col 1)) (loop (+ col 1) out) (done))]
                [(and (< col end) (<= (- end col) 9) (< end len)
                      (or (char=? (string-ref text end) #\.) (char=? (string-ref text end) #\)))
                      (ends? (+ end 1)))
                 (loop (+ end 1)
                       (cons (md-lists/line-marker col (string->number (substring text col end)) (string-ref text end))
                             out))]
                [else (done)])))))))

(define (md-lists/prefix-end text)
  (md-lists/container-end (md-lists/container-of text)))

(define (md-lists/numbers-at markers col)
  (map md-lists/line-marker-number (filter (lambda (m) (= (md-lists/line-marker-col m) col)) markers)))

;;; The ordered markers of lines `[start, end)` of `by-line`, a vector of each line's markers.
(define (md-lists/markers-in by-line start end)
  (append-map (lambda (line) (vector-ref by-line line)) (iota (- end start) start)))

;;; The columns at which `old` and `new`, the ordered markers of two runs of lines, hold different numbers.
(define (md-lists/changed-cols old new)
  (remove (lambda (col) (equal? (md-lists/numbers-at old col) (md-lists/numbers-at new col)))
          (list-delete-neighbor-dups equal? (list-sort < (map md-lists/line-marker-col (append old new))))))

;;; `old` holds the markers of the old lines; `reindented?` is true when only prefix blanks changed.
(define-record-type <md-lists/edited>
  (md-lists/edited start end old cols reindented?)
  md-lists/edited?
  (start md-lists/edited-start)
  (end md-lists/edited-end)
  (old md-lists/edited-old)
  (cols md-lists/edited-cols)
  (reindented? md-lists/edited-reindented?))

;;; `text` without the blanks in its container prefix, which `container` reads.
(define (md-lists/unindented text container)
  (let ([end (md-lists/container-end container)])
    (string-append (string-remove md-preview/blank? text 0 end) (string-copy text end))))

;;; The changes `hunks` made to ordered markers' numbers. See docs/lists.md's "Renumbering after an edit".
(define (md-lists/edited-hunks hunks)
  (define (side-text lines) (string-append (string-join lines "\n") "\n"))
  (define (edited hunk)
    (let* ([old-lines (hashmap-ref hunk 'old-lines)]
           [new-lines (hashmap-ref hunk 'new-lines)]
           [old-containers (list->vector (map md-lists/container-of old-lines))]
           [new-containers (list->vector (map md-lists/container-of new-lines))]
           [old-by-line (vector-map md-lists/container-markers old-containers)]
           [new-by-line (vector-map md-lists/container-markers new-containers)]
           [old-texts (list->vector old-lines)]
           [new-texts (list->vector new-lines)]
           [offset (hashmap-ref hunk 'new-start-line)])
      (define (unindented texts containers start end)
        (map (lambda (line) (md-lists/unindented (vector-ref texts line) (vector-ref containers line)))
             (iota (- end start) start)))
      ;; `part`'s line numbers count from the hunk's first line on each side.
      (define (part-edit part)
        (let* ([old-start (hashmap-ref part 'old-start-line)]
               [old-end (hashmap-ref part 'old-end-line)]
               [new-start (hashmap-ref part 'new-start-line)]
               [new-end (hashmap-ref part 'new-end-line)]
               [old (md-lists/markers-in old-by-line old-start old-end)]
               [new (md-lists/markers-in new-by-line new-start new-end)])
          (md-lists/edited (+ offset new-start)
                           (+ offset new-end)
                           old
                           (md-lists/changed-cols old new)
                           (and (< old-start old-end)
                                (equal? (unindented old-texts old-containers old-start old-end)
                                        (unindented new-texts new-containers new-start new-end))))))
      (cond
        [(null? (md-lists/changed-cols (md-lists/markers-in old-by-line 0 (length old-lines))
                                       (md-lists/markers-in new-by-line 0 (length new-lines))))
         '()]
        [(or (null? old-lines) (null? new-lines))
         (list (part-edit (hash 'old-start-line 0 'old-end-line (length old-lines)
                                'new-start-line 0 'new-end-line (length new-lines))))]
        [else
         (filter (lambda (e) (pair? (md-lists/edited-cols e)))
                 (map part-edit (hashmap-ref (diff-lines (side-text old-lines) (side-text new-lines)) 'hunks)))])))
  (append-map edited hunks))

;;; The `(start . end)` line ranges the lists `edited` renumbers lie on. See docs/lists.md's "Which lists".
(define (md-lists/edited-spans edited line-count line-info)
  (define (blank? line) (string-every md-preview/blank? (cdr (line-info line)) 0))
  (map (lambda (e)
         (cons (let back ([line (- (md-lists/edited-start e) 1)])
                 (if (and (> line 0) (blank? line)) (back (- line 1)) (max line 0)))
               (let forward ([line (md-lists/edited-end e)])
                 (cond
                   [(>= line line-count) line-count]
                   [(blank? line) (forward (+ line 1))]
                   [else (+ line 1)]))))
       edited))

;;; The events `edited` gives the list `numbered-list`. See docs/lists.md's "Renumbering after an edit".
(define (md-lists/list-events numbered-list edited)
  (let* ([numbered (md-lists/numbered-list-items numbered-list)]
         [base (md-lists/numbered-list-base numbered-list)]
         [cols (map md-lists/numbered-col numbered)]
         [event (lambda (n kind start) (md-lists/event (md-lists/numbered-capture n) kind start))]
         [delimiter (md-lists/numbered-delimiter (car numbered))]
         [delimited (lambda (old) (filter (lambda (m) (char=? (md-lists/line-marker-delimiter m) delimiter)) old))])
    (append-map (lambda (e)
                  (let* ([start (md-lists/edited-start e)]
                         [end (md-lists/edited-end e)]
                         [above? (lambda (n) (< (md-lists/numbered-line n) start))]
                         [before (take-while above? numbered)]
                         [rest (drop-while above? numbered)]
                         [inside (take-while (lambda (n) (< (md-lists/numbered-line n) end)) rest)]
                         [after (drop rest (length inside))]
                         [old-cols (map md-lists/line-marker-col (md-lists/edited-old e))]
                         [sibling? (lambda (c)
                                     (and (pair? before)
                                          (member c old-cols)
                                          (<= base c)
                                          (< c (md-lists/numbered-text-col (last before)))))]
                         [col (find (lambda (c) (or (member c cols) (sibling? c))) (md-lists/edited-cols e))])
                    (if col
                        (let ([old-numbers (md-lists/numbers-at (delimited (md-lists/edited-old e)) col)])
                          (cond
                            [(pair? inside)
                             (map (lambda (n) (event n (if (md-lists/edited-reindented? e) 'moved 'anchor) #f)) inside)]
                            [(pair? before) (list (event (last before) 'resume #f))]
                            [(and (pair? after) (pair? old-numbers)) (list (event (car after) 'start (car old-numbers)))]
                            [else '()]))
                        '())))
                edited)))

;;; The events `edited`, from `md-lists/edited-hunks`, gives `lists`, from `md-lists/numbered-lists`.
(define (md-lists/edited-events lists edited)
  (append-map (lambda (numbered) (md-lists/list-events numbered edited)) lists))

;;; Per item, the prefix of a new line `kind` (`'after` or `'before`) its line, or `#f`.
(define (md-lists/next-prefixes items lists kind)
  (let ([numbers (cdr (md-lists/renumber
                        lists
                        (map (lambda (item) (md-lists/event (and item (md-lists/item-marker item)) kind #f)) items)))])
    (map (lambda (item number) (and item (md-lists/next-prefix item number))) items numbers)))

;; ── Task boxes ────────────────────────────────────────────────────────────────

(define (md-lists/task? item)
  (and item (md-lists/item-task item)))

(define (md-lists/checked? item)
  (equal? (car (md-lists/item-task item)) md-preview/checked-box))

;;; See docs/lists.md's "Task boxes".
(define (md-lists/task-edits items primary-items)
  (let ([decider (or (find md-lists/task? primary-items) (find md-lists/task? items))])
    (if decider
        (let ([check? (not (md-lists/checked? decider))])
          (map (lambda (item)
                 (let ([mark (+ (md-preview/capture-start (md-lists/item-task item)) 1)])
                   (md-preview/edit mark (+ mark 1) (if check? "x" " "))))
               (filter (lambda (item) (and (md-lists/task? item) (not (eq? (md-lists/checked? item) check?))))
                       items)))
        '())))
