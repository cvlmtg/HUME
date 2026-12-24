;;; core:pickers

;; ── Config ────────────────────────────────────────────────────────────────────

(define pickers/untracked
  (call! "stdlib/config-boolean" "core:pickers" (plugin-config) 'untracked #t))

(define pickers/git-status-args
  (list "status" "--porcelain" "-z" "--no-renames"
        (if pickers/untracked "--untracked-files=all" "--untracked-files=no")))

;; ── Shared ────────────────────────────────────────────────────────────────────

;;; See README.md's "How it works".
(define (pickers/show! target place)
  (when target (place target)))

(define (pickers/open-file! path place)
  (pickers/show! (and path (open-buffer! path)) place))

(define (pickers/source-picker! pane prompt handler cmd args #:render [render #f])
  (picker-source-spawn! (picker-show! pane '()
                                      (call! "stdlib/picker-keymap" handler)
                                      #:prompt prompt
                                      #:render render)
                        cmd args #:nul #t))

;; ── Files picker ──────────────────────────────────────────────────────────────

;;; See README.md's "File source".
(define-command! "pickers/files"
  "Pick a file in the current directory and open it."
  (lambda (pane)
    (if (call! "stdlib/git-repo?")
        (pickers/source-picker! pane "files: " pickers/open-file!
                                "git" '("ls-files" "-z" "--cached" "--others" "--exclude-standard"))
        (let ([fd (or (find-program "fd") (find-program "fdfind"))])
          (if fd
              (pickers/source-picker! pane "files: " pickers/open-file! fd '("--type" "f" "-0"))
              (error "pickers/files: not inside a git repository and 'fd' is not installed — install fd (https://github.com/sharkdp/fd) to pick files outside git repos"))))))

;; ── Git-modified-files picker ────────────────────────────────────────────────

(define (pickers/status-path entry)
  (string-copy entry 3))

;;; See README.md's "Rows".
(define (pickers/status-span i c)
  (let ([scope (cond [(memv c '(#\A #\?)) "diff.plus"]
                     [(memv c '(#\D #\U)) "diff.minus"]
                     [(char=? c #\space) #f]
                     [else "diff.delta"])])
    (if scope
        (list (hash 'start-char i 'end-char (+ i 1) 'scope scope 'selected-scope "ui.text.focus"))
        '())))

(define (pickers/git-row entry budget)
  (hash 'text (if (< budget 4)
                  entry
                  (string-append (substring entry 0 3)
                                 (string-fit (pickers/status-path entry) (- budget 3) 'head)))
        'spans (append (pickers/status-span 0 (string-ref entry 0))
                       (pickers/status-span 1 (string-ref entry 1)))))

(define-command! "pickers/git-modified"
  "Pick a file with git changes and open it."
  (lambda (pane)
    (let ([root (call! "stdlib/git-toplevel")])
      (if root
          (pickers/source-picker!
           pane "git: "
           (lambda (entry place)
             (pickers/open-file! (and entry (path-join root (pickers/status-path entry))) place))
           "git" pickers/git-status-args
           #:render (lambda (rows budget query)
                      (map (lambda (row) (pickers/git-row (car row) budget)) rows)))
          (error "pickers/git-modified: not inside a git repository (or 'git' is not installed)")))))

;; ── Buffers picker ────────────────────────────────────────────────────────────

;;; See README.md's "Buffers".
(define (pickers/buffer-row row current)
  (let ([text (car row)]
        [buffer (cdr row)])
    (cond [(not (buffer-live? buffer)) text]
          [(buffer-dirty? buffer)
           (hash 'text text
                 'spans (list (hash 'start-char 0 'end-char (string-length text)
                                    'scope "diagnostic.warning.message-text"
                                    'selected-scope "diagnostic.warning.message"))
                 'selected-scope "diagnostic.warning.message")]
          [(equal? buffer current)
           (hash 'text text
                 'spans (list (hash 'start-char 0 'end-char (string-length text)
                                    'scope "markup.bold" 'selected-scope "ui.text.focus")))]
          [else text])))

(define-command! "pickers/buffers"
  "Fuzzy-pick an open buffer and switch to it."
  (lambda (pane)
    (let ([current (pane-buffer pane)])
      (picker-show! pane (map (lambda (buffer)
                                (cons (or (buffer-display-path buffer) (buffer-name buffer)) buffer))
                              (buffers))
                    (call! "stdlib/picker-keymap" pickers/show!)
                    #:prompt "buffers: "
                    #:render (lambda (rows budget query)
                               (map (lambda (row) (pickers/buffer-row row current)) rows))))))

;; ── Command palette ───────────────────────────────────────────────────────────

;;; See README.md's "Command picker".
(define pickers/key-separator " / ")

(define (pickers/widest texts)
  (apply max 0 (map string-width texts)))

(define (pickers/column-cells widest budget)
  (min widest (quotient budget 3)))

(define (pickers/pad text cells)
  (string-append text (make-string (- cells (string-width text)) #\space)))

(define (pickers/key-spans keys kept)
  (let loop ([keys keys] [start 0] [spans '()])
    (if (or (null? keys) (>= start kept))
        (reverse spans)
        (let ([end (+ start (string-length (car keys)))])
          (loop (cdr keys)
                (+ end (string-length pickers/key-separator))
                (cons (hash 'start-char start 'end-char (min end kept)
                            'scope "markup.raw.inline" 'selected-scope "ui.text.focus")
                      spans))))))

(define (pickers/command-row command keys key-cells name-cells)
  (let* ([fitted (string-fit keys key-cells 'tail)]
         [kept (if (string=? fitted keys)
                   (string-length keys)
                   (- (string-length fitted) 1))])
    (hash 'text (string-append (pickers/pad fitted key-cells) "  "
                               (pickers/pad (string-fit (hashmap-ref command 'name) name-cells 'tail)
                                            name-cells)
                               "  " (hashmap-ref command 'doc))
          'spans (pickers/key-spans (hashmap-ref command 'keys) kept))))

(define (pickers/command-entry command)
  (let ([name (hashmap-ref command 'name)]
        [keys (string-join (hashmap-ref command 'keys) pickers/key-separator)]
        [doc (hashmap-ref command 'doc)])
    (vector (cons name (cons keys command))
            (string-downcase name)
            (string-downcase keys)
            (string-downcase doc))))

(define (pickers/subsequence? word text)
  (let ([word-end (string-length word)]
        [text-end (string-length text)])
    (let loop ([i 0] [j 0])
      (cond [(= i word-end) #t]
            [(= j text-end) #f]
            [(char=? (string-ref word i) (string-ref text j)) (loop (+ i 1) (+ j 1))]
            [else (loop i (+ j 1))]))))

(define (pickers/word-rank word name keys doc)
  (cond [(string=? name word) 0]
        [(string-prefix? word name) 1]
        [(or (string-contains name (string-append "-" word))
             (string-contains name (string-append "/" word)))
         2]
        [(string-contains name word) 3]
        [(string-contains keys word) 4]
        [(string-contains doc word) 5]
        [(pickers/subsequence? word name) 6]
        [else #f]))

(define (pickers/command-rank entry words)
  (let loop ([words words] [total 0])
    (if (null? words)
        total
        (let ([rank (pickers/word-rank (car words) (vector-ref entry 1) (vector-ref entry 2)
                                       (vector-ref entry 3))])
          (and rank (loop (cdr words) (+ total rank)))))))

(define (pickers/ranked-commands entries words)
  (if (null? words)
      (map (lambda (entry) (vector-ref entry 0)) entries)
      (map cdr
           (list-stable-sort (lambda (a b) (< (car a) (car b)))
                             (filter-map (lambda (entry)
                                           (let ([rank (pickers/command-rank entry words)])
                                             (and rank (cons rank (vector-ref entry 0)))))
                                         entries)))))

(define (pickers/command-source entries)
  (lambda (token query)
    (picker-replace! token
                     (pickers/ranked-commands
                      entries
                      (remove string-null? (string-split (string-downcase query) " "))))))

(define-command! "pickers/commands"
  "Pick an editor command and run it."
  (lambda (pane)
    (let* ([entries (map pickers/command-entry (key-commands pane))]
           [items (pickers/ranked-commands entries '())]
           [key-widest (pickers/widest (map cadr items))]
           [name-widest (pickers/widest (map car items))]
           [token (picker-show-live!
                   pane
                   (hashmap-delete (call! "stdlib/picker-keymap"
                                          (lambda (row place)
                                            (when row
                                              (run-command-as-key! pane (hashmap-ref (cdr row) 'name)))))
                                   "ctrl-t" "ctrl-v" "ctrl-s")
                   #:source (pickers/command-source entries)
                   #:debounce-ms 30
                   #:prompt "commands: "
                   #:truncate 'tail
                   #:render (lambda (items budget query)
                              (let ([key-cells (pickers/column-cells key-widest budget)]
                                    [name-cells (pickers/column-cells name-widest budget)])
                                (map (lambda (item)
                                       (pickers/command-row (cddr item) (cadr item) key-cells name-cells))
                                     items))))])
      (when token (picker-replace! token items)))))

;; ── Keybindings ───────────────────────────────────────────────────────────────

(bind-key! 'normal "z f" "pickers/files")
(bind-key! 'normal "z b" "pickers/buffers")
(bind-key! 'normal "z m" "pickers/git-modified")
(bind-key! 'normal "H" "pickers/commands")
