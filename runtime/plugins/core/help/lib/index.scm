;;; core:help — lib/index.scm: the blocks of the manual's pages, and the names they define. See README.md's "Lookup".

(define help/folders '("reference" "reference/plugin-api" "core-plugins"))

(define-record-type <help/place>
  (help/make-place page title line)
  help/place?
  (page help/place-page)
  (title help/place-title)
  (line help/place-line))

(define (help/manual-dir)
  (let* ([runtime (runtime-dir)]
         [dir (and runtime (path-join runtime "manual"))])
    (unless (and dir (dir? dir))
      (error (string-append "help: the manual is missing from "
                            (or dir "HUME's runtime directory, which was not found"))))
    dir))

;;; `page`, a path such as "reference/settings.md", on disk.
(define (help/page-path page)
  (apply path-join (help/manual-dir) (string-split page "/")))

(define help/*lines* (box (hashmap (make-default-comparator))))

;;; `page`'s lines, read once a session.
(define (help/page-lines page)
  (or (hashmap-ref/default (unbox help/*lines*) page #f)
      (let ([lines (string-split (read-file (help/page-path page)) "\n")])
        (set-box! help/*lines* (hashmap-set (unbox help/*lines*) page lines))
        lines)))

(define (help/index-from s ch start)
  (string-index s (lambda (c) (char=? c ch)) start))

;;; The text of each code span in `text`. A span opens with a run of
;;; backticks and closes at the next run as long; a space at both of its ends
;;; is stripped, as in `` `` m a ` `` ``.
(define (help/code-spans text)
  (let loop ([i 0] [spans '()])
    (let* ([open (help/index-from text #\` i)]
           [run (and open (help/backticks text open))]
           [close (and open (help/backtick-run text (+ open run) run))])
      (cond
        [close
         (let* ([span (substring text (+ open run) close)]
                [n (string-length span)]
                [span (if (and (> n 2) (char=? (string-ref span 0) #\space)
                               (char=? (string-ref span (- n 1)) #\space))
                          (substring span 1 (- n 1))
                          span)])
           (loop (+ close run) (cons span spans)))]
        [open (loop (+ open run) spans)]
        [else (reverse spans)]))))

(define (help/backticks s i)
  (- (or (string-skip s (lambda (c) (char=? c #\`)) i) (string-length s)) i))

;;; The start of the first run of `n` backticks, no more and no fewer, in `s` from `i`, or `#f`.
(define (help/backtick-run s i n)
  (let ([at (help/index-from s #\` i)])
    (and at
         (let ([run (help/backticks s at)])
           (if (= run n) at (help/backtick-run s (+ at run) n))))))

(define (help/drop-prefix prefix s)
  (if (string-prefix? prefix s) (string-drop s (string-length prefix)) s))

;;; The name a code span defines, or a query names: see README.md's "Lookup".
(define (help/name text)
  (let* ([trimmed (string-trim-both text)]
         [typed? (string-prefix? ":" trimmed)]
         [word (if typed?
                   (let ([s (help/drop-prefix ":" trimmed)])
                     (substring s 0 (or (help/index-from s #\space 0) (string-length s))))
                   trimmed)]
         [word (if (and typed? (> (string-length word) 1) (string-suffix? "!" word))
                   (substring word 0 (- (string-length word) 1))
                   word)]
         [word (help/drop-prefix "'" word)])
    (if (and (>= (string-length word) 2) (string-prefix? "\"" word) (string-suffix? "\"" word))
        (substring word 1 (- (string-length word) 1))
        word)))

(define (help/fence? line) (string-prefix? "```" (string-trim-both line)))

;;; The text of the page's level 1 heading, or `page`.
(define (help/page-title lines page)
  (let ([heading (find (lambda (line) (string-prefix? "# " line)) lines)])
    (if heading (string-trim-both (string-drop heading 2)) page)))

;;; The term of the block marker `line`, `#### term`, or `#f`.
(define (help/marker-term line)
  (and (string-prefix? "#### " line)
       (let ([term (string-trim-both (string-drop line 5))])
         (and (not (string-null? term)) term))))

;;; The `label . value` pairs of a block's label lines, `Label: value`.
(define (help/labels lines)
  (let loop ([rest lines] [labels '()])
    (let* ([line (and (pair? rest) (car rest))]
           [colon (and line (string-contains line ": "))])
      (if (and colon (not (help/index-from (substring line 0 colon) #\` 0)))
          (loop (cdr rest)
                (cons (cons (substring line 0 colon) (string-drop line (+ colon 2))) labels))
          (reverse labels)))))

;;; A block: its 0-based marker line, its term, its labels, its position in
;;; the page's blocks and the text of the heading above it, or `#f`.
(define-record-type <help/block>
  (help/make-block line term labels ordinal heading)
  help/block?
  (line help/block-line)
  (term help/block-term)
  (labels help/block-labels)
  (ordinal help/block-ordinal)
  (heading help/block-heading))

;;; The place of `block` on `page`, titled by the page's `title` and the
;;; heading above the block, unless that heading is the title.
(define (help/block-place page title block)
  (let ([heading (help/block-heading block)])
    (help/make-place page
                     (if (and heading (not (equal? heading title)))
                         (string-append title " › " heading)
                         title)
                     (help/block-line block))))

(define (help/block-label block name)
  (let ([label (assoc name (help/block-labels block))])
    (and label (cdr label))))

;;; The blocks of `lines`, those in a code block left out. A block's labels
;;; are the first paragraph after its marker.
(define (help/blocks lines)
  (let ([headings (fold (lambda (heading map) (hashmap-set map (car heading) (cdr heading)))
                        (hashmap (make-default-comparator))
                        (help/headings lines))])
    (let loop ([rest lines] [at 0] [fence? #f] [heading #f] [blocks '()])
      (if (null? rest)
          (reverse blocks)
          (let* ([line (car rest)]
                 [term (and (not fence?) (help/marker-term line))])
            (cond
              [(help/fence? line) (loop (cdr rest) (+ at 1) (not fence?) heading blocks)]
              [term
               (let ([after (if (and (pair? (cdr rest)) (string-null? (string-trim-both (cadr rest))))
                                (cddr rest)
                                (cdr rest))])
                 (loop (cdr rest) (+ at 1) #f heading
                       (cons (help/make-block at term (help/labels after) (length blocks) heading) blocks)))]
              [else (loop (cdr rest) (+ at 1) fence?
                          (or (hashmap-ref/default headings at #f) heading) blocks)]))))))

;;; Whether `block` is a key's own block that names the command it runs,
;;; which that command's own block covers.
(define (help/names-command? block)
  (let ([command (help/block-label block "Command")])
    (and command (pair? (help/code-spans command)))))

;;; `definitions` in page order, with each run of them in one block or
;;; consecutive blocks under one heading naming one key, its `key` of a
;;; definition, kept at its first. `block` reads a definition's block.
(define (help/first-of-runs definitions key block)
  (let loop ([rest definitions] [last (hashmap (make-default-comparator))] [kept '()])
    (if (null? rest)
        (reverse kept)
        (let* ([definition (car rest)]
               [this (block definition)]
               [before (hashmap-ref/default last (key definition) #f)]
               [continues? (and before
                                (<= (- (help/block-ordinal this) 1) (help/block-ordinal before))
                                (equal? (help/block-heading before) (help/block-heading this)))])
          (loop (cdr rest)
                (hashmap-set last (key definition) this)
                (if continues? kept (cons definition kept)))))))

;;; The `(name . block)` definitions of `lines`.
(define (help/definitions lines)
  (help/first-of-runs
    (append-map (lambda (block)
                  (if (help/names-command? block)
                      '()
                      (filter-map (lambda (span)
                                    (let ([name (help/name span)])
                                      (and (not (string-null? name)) (cons name block))))
                                  (help/code-spans (help/block-term block)))))
                (help/blocks lines))
    car cdr))

(define help/*index* (box #f))

(define (help/pages)
  (let ([dir (help/manual-dir)])
    (append-map
      (lambda (folder)
        (let ([path (path-join dir folder)])
          (if (dir? path)
              (map (lambda (file) (string-append folder "/" file))
                   (filter (lambda (file) (string-suffix? ".md" file)) (dir-entries path)))
              '())))
      help/folders)))

;;; A hashmap from each key the `definitions` of a page name to the `entry`
;;; each makes, in page order. `entry` takes the page, its title and a
;;; definition; `key` reads a definition's key.
(define (help/build-index definitions key entry)
  (fold (lambda (page index)
          (let* ([lines (help/page-lines page)]
                 [title (help/page-title lines page)])
            (fold (lambda (definition index)
                    (hashmap-update!/default index (key definition)
                                             (lambda (entries) (append entries (list (entry page title definition))))
                                             '()))
                  index
                  (definitions lines))))
        (hashmap (make-default-comparator))
        (help/pages)))

;;; Every name the manual defines, each with its places in page order.
(define (help/index)
  (or (unbox help/*index*)
      (let ([index (help/build-index help/definitions car
                                     (lambda (page title definition)
                                       (help/block-place page title (cdr definition))))])
        (set-box! help/*index* index)
        index)))

(define (help/places name)
  (hashmap-ref/default (help/index) name '()))

(define (help/names)
  (list-sort string<? (hashmap-keys (help/index))))

;;; Every `(name . place)` pair, by name.
(define (help/entries)
  (append-map (lambda (name) (map (lambda (place) (cons name place)) (help/places name)))
              (help/names)))
