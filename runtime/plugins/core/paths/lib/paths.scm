;;; core:paths — paths.scm. See README.md.

;; ── Link syntaxes ─────────────────────────────────────────────────────────────

(define paths/*syntaxes* (box (hash)))

;;; See README.md's "Link syntax of a language".
(define (paths/set-link-syntax! language chars site-at follow!)
  (set-box! paths/*syntaxes* (hashmap-set (unbox paths/*syntaxes*) language (cons site-at follow!)))
  (set-completion-triggers! language "paths" chars))

;;; `(site-at . follow!)` of `pane`'s language, or `#f`.
(define (paths/syntax pane)
  (hashmap-ref/default (unbox paths/*syntaxes*) (get-buffer-option pane 'language) #f))

;; ── Path text ─────────────────────────────────────────────────────────────────

;;; See README.md's "Path text".
(define paths/path-run "[^\\s\"'`<>()\\[\\]{}|,;:=*?&$!#\\\\\\p{ps}\\p{pe}\\p{pi}\\p{pf}]+")

(define paths/typed-pattern (regex (string-append paths/path-run "$")))

(define paths/typed-limit 4096)

(define (paths/slash? c) (char=? c #\/))

;; ── Resolving ─────────────────────────────────────────────────────────────────

;;; The paths `text` may name, in the order they are tried. See README.md's "Resolving".
(define (paths/candidates pane text)
  (let ([expanded (expand-home text)]
        [file (buffer-path pane)])
    (if (equal? expanded text)
        (delete-duplicates
          (filter-map (lambda (folder) (call! "stdlib/resolve-path" text folder))
                      (if file (list (path-parent file) (cwd)) (list (cwd)))))
        (list expanded))))

;; ── Completion ────────────────────────────────────────────────────────────────

(define paths/file-kind 17)

(define paths/folder-kind 19)

;;; The site of the path typed before `head`, or `#f`. See README.md's "Sites".
(define (paths/plain-site pane head)
  (let* ([line-start (line->char-offset pane (char-offset->line pane head))]
         [before (buffer-text pane #:range (hash 'start-char (max line-start (- head paths/typed-limit))
                                                 'end-char head))]
         [found (string-matches before paths/typed-pattern)]
         [typed (if (pair? found) (substring before (car (car found)) (cdr (car found))) "")])
    (and (string-contains typed "/")
         (not (equal? typed "/"))
         (not (string-contains typed "//"))
         (list typed
               (lambda (dir-part) (paths/candidates pane dir-part))
               (lambda (path folder?) (cons path 0))))))

;;; What an entry completes to: `text` replaces the typed path and `past` characters after the
;;; cursor.
(define-record-type <paths/completed>
  (paths/completed label path folder? text past)
  paths/completed?
  (label paths/completed-label)
  (path paths/completed-path)
  (folder? paths/completed-folder?)
  (text paths/completed-text)
  (past paths/completed-past))

;;; The `paths/completed` of `entry`, or `#f` when `write` leaves it out.
(define (paths/complete-entry entry dir-part write)
  (let* ([folder? (string-suffix? "/" entry)]
         [path (string-append dir-part (if folder? (string-trim-right entry paths/slash?) entry))]
         [written (write path folder?)])
    (and written
         (paths/completed entry path folder? (car written) (cdr written)))))

;;; The item of `completed`, its edit starting `kept` characters into the typed path.
;;; `range-past` is the edit's range, given how many characters after the cursor it covers.
(define (paths/item completed kept range-past)
  (hash "label" (paths/completed-label completed)
        "filterText" (string-drop (paths/completed-path completed) kept)
        "kind" (if (paths/completed-folder? completed) paths/folder-kind paths/file-kind)
        "textEdit" (hash "range" (range-past (paths/completed-past completed))
                         "newText" (string-drop (paths/completed-text completed) kept))))

;;; How much of the typed path every one of `completed` leaves as it is. See README.md's
;;; "Answering".
(define (paths/kept completed dir-part)
  (if (every (lambda (one) (string-prefix? dir-part (paths/completed-text one))) completed)
      (string-length dir-part)
      0))

;;; Answers with what the site `typed`, `folders`, `write` lists. See README.md's "Completion".
(define (paths/list-site! id pane head typed folders write)
  (let* ([slash (string-index-right typed paths/slash?)]
         [name-start (if slash (+ slash 1) 0)]
         [dir-part (substring typed 0 name-start)]
         [name (string-drop typed name-start)]
         [folder (find dir? (folders dir-part))])
    (if folder
        (let* ([completed (filter-map (lambda (entry) (paths/complete-entry entry dir-part write))
                                      (path-entries folder (if (string-prefix? "." name) "." "")))]
               [kept (paths/kept completed dir-part)]
               [line (char-offset->line pane head)]
               [col (- head (line->char-offset pane line))]
               [start (hash "line" line "character" (+ (- col (string-length typed)) kept))]
               [range-to (lambda (end)
                           (hash "start" start "end" (hash "line" line "character" end)))]
               [range (range-to col)]
               [range-past (lambda (past) (if (= past 0) range (range-to (+ col past))))])
          (completion-emit! id
            (map (lambda (one) (paths/item one kept range-past)) completed)
            #:incomplete (equal? name "")))
        (completion-emit! id '()))))

(define (paths/site-at pane head)
  (let ([syntax (paths/syntax pane)])
    (or (and syntax ((car syntax) pane head))
        (paths/plain-site pane head))))

(define (paths/complete! id pane prefix)
  (let* ([head (call! "stdlib/cursor-char-offset" (pane-selections pane))]
         [site (and head (paths/site-at pane head))])
    (if site
        (apply paths/list-site! id pane head site)
        (completion-emit! id '()))))
