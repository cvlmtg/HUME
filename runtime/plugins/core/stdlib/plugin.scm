;;; core:stdlib

;; ── Selection helpers (internal) ────────────────────────────────────────────
;; Over pane-selections' entries — see README.md's "Selections".

(define (stdlib/primary-selection sels)
  (and sels (find selection-primary? sels)))

(define (stdlib/single-selection? sels)
  (and sels (= (length sels) 1)))

(define (stdlib/all-single-char? sels)
  (and sels
       (every (lambda (sel) (= (selection-anchor sel) (selection-head sel))) sels)))

(define (stdlib/cursor-char-offset sels)
  (let ((primary (stdlib/primary-selection sels)))
    (and primary (selection-head primary))))

;; ── Git probe ────────────────────────────────────────────────────────────────

;;; See README.md's "Git".
(define (stdlib/git-repo?)
  (and (find-program "git")
       (trust-program? (cwd))
       (let ([result (run-capture! "git" '("rev-parse" "--is-inside-work-tree"))])
         (equal? "true" (string-trim-both (hashmap-ref result 'stdout))))))

;; ── Paths in text ────────────────────────────────────────────────────────────

;;; See README.md's "Paths in text".
(define (stdlib/network-path? path)
  (let ([slash-at? (lambda (i) (memv (string-ref path i) '(#\/ #\\)))])
    (and (>= (string-length path) 2) (slash-at? 0) (slash-at? 1) #t)))

(define (stdlib/resolve-path text folder)
  (cond
    [(stdlib/network-path? text) #f]
    [folder (path-join folder text)]
    [(path-absolute? text) text]
    [else #f]))

(define (stdlib/path-kind path)
  (cond
    [(file? path) 'file]
    [(dir? path) 'folder]
    [else #f]))

(define (stdlib/split-fragment link)
  (let ([at (string-contains link "#")])
    (if at
        (cons (substring link 0 at) (string-drop link (+ at 1)))
        (cons link #f))))

;; ── Matches in a line ────────────────────────────────────────────────────────

(define (stdlib/match-at line col pattern)
  (find (lambda (span) (and (<= (car span) col) (< col (cdr span))))
        (string-matches line pattern)))

;; ── URLs in text ─────────────────────────────────────────────────────────────

;;; See README.md's "URLs in text".
(define stdlib/url-start "(?:\\b(?:mailto|tel):|[a-z][a-z0-9+.-]+://)")
(define stdlib/url-start-pattern (regex stdlib/url-start))
(define stdlib/url-pattern (regex (string-append "^" stdlib/url-start "[^\\s]+$")))

(define (stdlib/url? text)
  (pair? (string-matches text stdlib/url-pattern)))

(define stdlib/url-run
  (regex "[^\\s\"'<>\\\\^`{|}[\\p{ps}\\p{pe}\\p{pi}\\p{pf}--()\\[\\]]]+"))

(define (stdlib/url-trailing? c)
  (string-index "?!.,:;*_~" (lambda (trailing) (char=? c trailing))))

;;; Where the URL that starts at `start` in `run` ends.
(define (stdlib/url-end run start)
  (let loop ([i start] [parens 0] [brackets 0])
    (let ([c (and (< i (string-length run)) (string-ref run i))])
      (cond
        [(or (not c)
             (and (char=? c #\)) (= parens 0))
             (and (char=? c #\]) (= brackets 0)))
         (string-length (string-trim-right (substring run 0 i) stdlib/url-trailing?))]
        [(char=? c #\() (loop (+ i 1) (+ parens 1) brackets)]
        [(char=? c #\)) (loop (+ i 1) (- parens 1) brackets)]
        [(char=? c #\[) (loop (+ i 1) parens (+ brackets 1))]
        [(char=? c #\]) (loop (+ i 1) parens (- brackets 1))]
        [else (loop (+ i 1) parens brackets)]))))

(define (stdlib/url-at line col)
  (let ([span (stdlib/match-at line col stdlib/url-run)])
    (and span
         (let* ([run-start (car span)]
                [run (substring line run-start (cdr span))]
                [at (- col run-start)])
           (let loop ([starts (string-matches run stdlib/url-start-pattern)])
             (and (pair? starts)
                  (<= (car (car starts)) at)
                  (let* ([start (car (car starts))]
                         [end (stdlib/url-end run start)])
                    (if (and (> end at) (> end (cdr (car starts))))
                        (cons (+ run-start start) (+ run-start end))
                        (loop (cdr starts))))))))))

;; ── System apps ───────────────────────────────────────────────────────────────

;;; See README.md's "System apps".
(define stdlib/opened-schemes '("http:" "https:" "mailto:"))

;;; The URL or file `target` as the system's opener takes it.
(define (stdlib/opener-target target)
  (cond
    [(not (stdlib/url? target)) (path-join (cwd) target)]
    [(let ([lower (string-downcase target)])
       (any (lambda (scheme) (string-prefix? scheme lower)) stdlib/opened-schemes))
     target]
    [else
     (error (string-append "stdlib/open-externally!: opens only http, https and mailto links, not "
                           target))]))

(define (stdlib/open-externally! target)
  (let* ([target (stdlib/opener-target target)]
         [command (case (platform-os)
                    [(macos) (list "open" target)]
                    [(windows) (list "rundll32" "url.dll,FileProtocolHandler" target)]
                    [else (list "xdg-open" target)])])
    (spawn-async!
      (car command)
      (cdr command)
      (lambda (result)
        (unless (equal? (hashmap-ref result 'exit) 0)
          (log! 'warning (string-append "stdlib/open-externally!: could not open " target ": "
                                        (string-trim-both (hashmap-ref result 'stderr))))))
      #:cwd (plugin-dir))))

;; ── Picker keymap ─────────────────────────────────────────────────────────────

;;; The placements a picker handler is given: see README.md's "Picker keymap".
(define (stdlib/go-to shown at)
  (cond
    [(not (and shown at)) shown]
    [(goto-location! shown at)]
    [else (log! 'warning "the location no longer exists") #f]))

(define (stdlib/in-pane target #:at [at #f])
  (stdlib/go-to (if at (focused-pane) (switch-to-buffer! (focused-pane) target)) at))

(define (stdlib/with-tab target #:at [at #f])
  (stdlib/go-to (open-tab! target) at))

(define (stdlib/with-vsplit target #:at [at #f])
  (stdlib/go-to (split-pane! (focused-pane) target #:vertical #t) at))

(define (stdlib/with-split target #:at [at #f])
  (stdlib/go-to (split-pane! (focused-pane) target) at))

(define (stdlib/picker-accept handler place)
  (lambda (item token)
    (picker-close! token)
    (handler item place)))

(define (stdlib/picker-mover count by)
  (lambda (token)
    (picker-move! token count #:by by)))

;;; See README.md's "Picker keymap".
(define (stdlib/picker-keymap handler)
  (hash "down" (stdlib/picker-mover 1 'row)
        "ctrl-n" (stdlib/picker-mover 1 'row)
        "up" (stdlib/picker-mover -1 'row)
        "ctrl-p" (stdlib/picker-mover -1 'row)
        "pagedown" (stdlib/picker-mover 1 'page)
        "pageup" (stdlib/picker-mover -1 'page)
        "ctrl-d" (stdlib/picker-mover 1 'half-page)
        "ctrl-u" (stdlib/picker-mover -1 'half-page)
        "esc" (lambda (token) (picker-close! token))
        "enter" (stdlib/picker-accept handler stdlib/in-pane)
        "ctrl-o" (stdlib/picker-accept handler stdlib/in-pane)
        "ctrl-t" (stdlib/picker-accept handler stdlib/with-tab)
        "ctrl-v" (stdlib/picker-accept handler stdlib/with-vsplit)
        "ctrl-s" (stdlib/picker-accept handler stdlib/with-split)))

;; ── Command-argument helper ──────────────────────────────────────────────────

(define (stdlib/resolve-lang-arg pane cmd arg)
  (let ([name (if (string? arg) arg (get-buffer-option pane "language"))])
    (if (not (equal? name ""))
        name
        (begin
          (log! 'info (string-append cmd ": no language given and current buffer has no language set"))
          #f))))

;; ── Word tokenization ─────────────────────────────────────────────────────────

;;; `split-words` with `buffer`'s `word-chars` — see README.md's "Word tokenization".
(define (stdlib/split-words buffer str)
  (split-words str (get-buffer-option buffer "word-chars")))

;; ── Reports ───────────────────────────────────────────────────────────────────
;; See README.md's "Reports".

(define (stdlib/report-section title items hint)
  (string-append
    title " (" (number->string (length items)) ")"
    (if (and hint (not (null? items))) (string-append ", " hint) "")
    "\n"
    (if (null? items)
        "  none\n"
        (string-join (map (lambda (item) (string-append "  " item "\n")) items) ""))))

(define (stdlib/show-report! pane name sections)
  (switch-to-buffer! pane (read-only-buffer! name (string-join sections "\n"))))

;; ── Plugin config helpers ────────────────────────────────────────────────────

(define (stdlib/config-value cfg key default)
  (unless (symbol? key)
    (error "stdlib/config: the key must be a symbol" key))
  (if (hashmap-contains? cfg key) (hashmap-ref cfg key) default))

(define (stdlib/config-key-error plugin key problem . irritants)
  (apply error (string-append plugin ": '" (symbol->string key) " " problem) irritants))

(define (stdlib/config-boolean plugin cfg key default)
  (let ([v (stdlib/config-value cfg key default)])
    (unless (boolean? v)
      (stdlib/config-key-error plugin key "must be #t or #f"))
    v))

(define (stdlib/config-string plugin cfg key default)
  (let ([v (stdlib/config-value cfg key default)])
    (unless (string? v)
      (stdlib/config-key-error plugin key "must be a string"))
    v))

(define (stdlib/config-enum plugin cfg key default allowed)
  (let ([v (stdlib/config-value cfg key default)])
    (unless (memq v allowed)
      (stdlib/config-key-error
        plugin key
        (string-append
          "must be one of "
          (string-join (map (lambda (s) (string-append "'" (symbol->string s))) allowed) ", ")
          ", got")
        v))
    v))

(define (stdlib/config-integer plugin cfg key default minimum)
  (unless (integer? minimum)
    (error (string-append plugin ": the minimum must be an integer for") key))
  (let ([v (stdlib/config-value cfg key default)])
    (unless (and (integer? v) (>= v minimum))
      (stdlib/config-key-error
        plugin key (string-append "must be an integer >= " (number->string minimum))))
    v))

(define (stdlib/config-list plugin cfg key default)
  (let ([v (stdlib/config-value cfg key default)])
    (unless (and (list? v) (every string? v))
      (stdlib/config-key-error plugin key "must be a list of strings"))
    v))

;; ── LSP request batches ──────────────────────────────────────────────────────
;;; See README.md's "LSP request batches".

(define-record-type <stdlib/batch-key>
  (stdlib/batch-key subkeys current)
  stdlib/batch-key?
  (subkeys stdlib/batch-key-subkeys set-stdlib/batch-key-subkeys!)
  (current stdlib/batch-key-current set-stdlib/batch-key-current!))

(define (stdlib/lsp-batch-key) (stdlib/batch-key '() (hash)))

(define stdlib/*batch-serial* 0)

(define (stdlib/batch-start! batch pane)
  (set! stdlib/*batch-serial* (+ stdlib/*batch-serial* 1))
  (let ([current (stdlib/batch-key-current batch)])
    (set-stdlib/batch-key-current! batch
      (hashmap-set
        (fold (lambda (bkey kept)
                 (if (buffer-live? (car (hashmap-ref kept bkey))) kept (hashmap-delete kept bkey)))
               current
               (hashmap-keys current))
        (pane-buffer pane)
        (cons pane stdlib/*batch-serial*))))
  stdlib/*batch-serial*)

(define (stdlib/batch-current? batch pane serial)
  (let ([entry (hashmap-ref/default (stdlib/batch-key-current batch) (pane-buffer pane) #f)])
    (and entry (= (cdr entry) serial))))

(define (stdlib/batch-finish! batch pane)
  (set-stdlib/batch-key-current! batch
    (hashmap-delete (stdlib/batch-key-current batch) (pane-buffer pane))))

(define (stdlib/batch-mint-subkey! batch)
  (let ([key (lsp-supersede-key)])
    (set-stdlib/batch-key-subkeys! batch (append (stdlib/batch-key-subkeys batch) (list key)))
    key))

(define (stdlib/batch-of options)
  (cond
    [(not options) #f]
    [(not (hashmap? options)) (error "stdlib/lsp-batch: options must be #f or a hashmap")]
    [else
     (for-each
       (lambda (option)
         (unless (eq? option 'supersede)
           (error (string-append "stdlib/lsp-batch: unknown option " (symbol->string option)))))
       (hashmap-keys options))
     (let ([batch (hashmap-ref/default options 'supersede #f)])
       (unless (stdlib/batch-key? batch)
         (error "stdlib/lsp-batch: 'supersede takes a stdlib/lsp-batch-key"))
       batch)]))

(define (stdlib/lsp-batch pane requests callback options)
  (let* ([batch (stdlib/batch-of options)]
         [n (length requests)]
         [answers (box (hash))]
         [serial (and batch (stdlib/batch-start! batch pane))])
    (when batch
      (let ([keys (stdlib/batch-key-subkeys batch)])
        (when (> (length keys) n)
          (for-each (lambda (key) (lsp-cancel! pane key)) (list-tail keys n)))))
    (if (= n 0)
        (begin
          (when batch (stdlib/batch-finish! batch pane))
          (callback '()))
        (let loop ([rest requests] [index 0]
                   [keys (if batch (stdlib/batch-key-subkeys batch) '())])
          (unless (null? rest)
            ((car rest)
             (cond
               [(not batch) #f]
               [(pair? keys) (car keys)]
               [else (stdlib/batch-mint-subkey! batch)])
             (lambda args
               (let ([got (unbox answers)])
                 (when (hashmap-contains? got index)
                   (error (string-append "stdlib/lsp-batch: request " (number->string index)
                                         " answered twice")))
                 (set-box! answers (hashmap-set got index args))
                 (when (and (= (hashmap-size (unbox answers)) n)
                            (or (not batch) (stdlib/batch-current? batch pane serial)))
                   (when batch (stdlib/batch-finish! batch pane))
                   (callback (map (lambda (i) (hashmap-ref (unbox answers) i)) (iota n)))))))
            (loop (cdr rest) (+ index 1) (if (pair? keys) (cdr keys) '())))))))

;; ── call!-able functions (public API) ───────────────────────────────────────

(define-function! "stdlib/primary-selection"
  "The primary selection in the given list, or #f."
  stdlib/primary-selection)

(define-function! "stdlib/all-single-char?"
  "Test whether every selection covers one character."
  stdlib/all-single-char?)

(define-function! "stdlib/single-selection?"
  "Test whether a selection list holds one selection."
  stdlib/single-selection?)

(define-function! "stdlib/cursor-char-offset"
  "Return the char offset of the primary cursor."
  stdlib/cursor-char-offset)

(define-function! "stdlib/git-repo?"
  "#t iff the editor's cwd is inside a git work tree."
  stdlib/git-repo?)

(define-function! "stdlib/network-path?"
  "#t for a path that starts with two slashes."
  stdlib/network-path?)

(define-function! "stdlib/resolve-path"
  "The path a text names when read from a folder, or #f."
  stdlib/resolve-path)

(define-function! "stdlib/path-kind"
  "'file for a regular file, 'folder for a folder, else #f."
  stdlib/path-kind)

(define-function! "stdlib/split-fragment"
  "A link's text before its first #, paired with the text after it or #f."
  stdlib/split-fragment)

(define-function! "stdlib/match-at"
  "The span of a pattern's match around a column of a line, or #f."
  stdlib/match-at)

(define-function! "stdlib/url?"
  "#t for text that is a URL."
  stdlib/url?)

(define-function! "stdlib/url-at"
  "The span of the URL around a column of a line, or #f."
  stdlib/url-at)

(define-function! "stdlib/open-externally!"
  "Open a URL or a file in the system's app for it."
  stdlib/open-externally!)

(define-function! "stdlib/resolve-lang-arg"
  "Resolve a typed command's language argument."
  stdlib/resolve-lang-arg)

(define-function! "stdlib/report-section"
  "Format one section of a report as text."
  stdlib/report-section)

(define-function! "stdlib/show-report!"
  "Show report sections in a read-only buffer."
  stdlib/show-report!)

(define-function! "stdlib/config-boolean"
  "Read a boolean setting from a plugin's config."
  stdlib/config-boolean)

(define-function! "stdlib/config-string"
  "Read a string setting from a plugin's config."
  stdlib/config-string)

(define-function! "stdlib/config-enum"
  "Read a symbol setting from a plugin's config."
  stdlib/config-enum)

(define-function! "stdlib/config-integer"
  "Read an integer setting from a plugin's config."
  stdlib/config-integer)

(define-function! "stdlib/config-list"
  "Read a string list setting from a plugin's config."
  stdlib/config-list)

(define-function! "stdlib/with-tab"
  "Show a buffer in a new tab."
  stdlib/with-tab)

(define-function! "stdlib/with-vsplit"
  "Show a buffer in a new side-by-side split."
  stdlib/with-vsplit)

(define-function! "stdlib/with-split"
  "Show a buffer in a new stacked split."
  stdlib/with-split)

(define-function! "stdlib/picker-keymap"
  "Return the default keymap for a picker."
  stdlib/picker-keymap)

(define-function! "stdlib/lsp-batch-key"
  "Make a key that lets an LSP batch replace another."
  stdlib/lsp-batch-key)

(define-function! "stdlib/lsp-batch"
  "Send LSP requests as one batch with one callback."
  stdlib/lsp-batch)

(define-function! "stdlib/split-words"
  "Split a string into words by a buffer's settings."
  stdlib/split-words)
