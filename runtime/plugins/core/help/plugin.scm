;;; core:help — plugin.scm. See README.md.

(include "lib/index.scm")
(include "lib/links.scm")
(include "lib/keys.scm")

;; ── The help buffer ───────────────────────────────────────────────────────────

(define help/keymap "help")
(define help/*buffer* (box #f))
(define help/*page* (box #f))
(define help/*back* (box '()))
(define help/*forward* (box '()))

(define (help/open?)
  (let ([buffer (unbox help/*buffer*)])
    (and buffer (buffer-live? buffer))))

(define (help/check-pane pane)
  (unless (and (help/open?) (equal? (pane-buffer pane) (unbox help/*buffer*)))
    (error "help: this pane shows no help page")))

;;; The pane that shows `buffer`: see README.md's "Where help opens".
(define (help/present! pane buffer)
  (let ([shown (buffer-panes buffer #:active-tab #t)])
    (cond
      [(pair? shown) (focus-pane! (car shown)) (car shown)]
      [(split-pane! pane buffer)]
      [else (switch-to-buffer! pane buffer)])))

;;; Show the `(page . line)` place `place`, the cursor on its line.
(define (help/show! pane place)
  (let* ([text (string-join (help/page-lines (car place)) "\n")]
         [buffer (read-only-buffer! "help" text)]
         [shown (help/present! pane buffer)])
    (set-box! help/*buffer* buffer)
    (set-box! help/*page* (car place))
    (set-buffer-option! buffer "language" "markdown")
    (set-buffer-option! buffer "wrap-mode" "indent")
    (attach-keymap! buffer help/keymap)
    (goto-location! shown (hash 'target shown 'char-offset (line->char-offset buffer (cdr place))))))

(define (help/here pane)
  (cons (unbox help/*page*) (pane-cursor-line pane)))

;;; Show `place`, the page a pane shows now going on the back list.
(define (help/visit! pane place)
  (if (help/open?)
      (let ([shown (buffer-panes (unbox help/*buffer*))])
        (when (pair? shown)
          (set-box! help/*back* (cons (help/here (car shown)) (unbox help/*back*)))))
      (set-box! help/*back* '()))
  (set-box! help/*forward* '())
  (help/show! pane place))

(define (help/step! pane from to)
  (help/check-pane pane)
  (let ([places (unbox from)])
    (if (null? places)
        (log! 'info "help: no page to go to")
        (begin
          (set-box! to (cons (help/here pane) (unbox to)))
          (set-box! from (cdr places))
          (help/show! pane (car places))))))

;; ── :help ─────────────────────────────────────────────────────────────────────

;;; The text to look up: the argument, else the selected text, else `#f`.
(define (help/query pane arg)
  (let ([text (if (and (string? arg) (not (string-null? (string-trim-both arg))))
                  arg
                  (let ([sel (call! "stdlib/primary-selection" (pane-selections pane))])
                    (and sel
                         (not (= (selection-anchor sel) (selection-head sel)))
                         (buffer-text pane #:range (hash 'start-char (selection-start-char sel)
                                                         'end-char (selection-end-char sel))))))])
    (and text (string-trim-both text))))

;;; Show the places `text` names as a name and as a key, a place found as
;;; both counted once: one opens, several open a picker.
(define (help/look-up! pane text)
  (let* ([name (help/name text)]
         [keys (help/query-keys text)]
         [named (map (lambda (place) (cons name place)) (help/places name))])
    (let-values ([(keyed undocumented) (if keys (help/key-entries pane keys) (values '() '()))])
      (let ([entries (append named
                             (remove (lambda (entry)
                                       (any (lambda (name) (help/same-place? (cdr name) (cdr entry))) named))
                                     keyed))])
        (cond
          [(and (pair? entries) (pair? (cdr entries))) (help/pick! pane entries)]
          [(pair? entries) (help/open-place! pane (cdar entries))]
          [(pair? undocumented)
           (error (string-append "help: " keys " runs " (car undocumented) ", which has no manual entry"))]
          [else (error (string-append "help: no manual entry for " text))])))))

(define (help/same-place? a b)
  (and (equal? (help/place-page a) (help/place-page b)) (= (help/place-line a) (help/place-line b))))

(define (help/open-place! pane place)
  (help/visit! pane (cons (help/place-page place) (help/place-line place))))

;;; A picker row: its text with the page title in parentheses, in italics
;;; unless the row is selected.
(define (help/render-rows rows budget query)
  (map (lambda (row)
         (let* ([text (car row)]
                [end (string-length text)])
           (hash 'text text
                 'spans (list (hash 'start-char (- end (string-length (help/place-title (cdr row))) 2)
                                    'end-char end
                                    'scope "markup.italic" 'selected-scope "ui.text.focus")))))
       rows))

(define (help/pick! pane entries)
  (picker-show! pane
                (map (lambda (entry)
                       (cons (string-append (car entry) "  (" (help/place-title (cdr entry)) ")") (cdr entry)))
                     entries)
                (hashmap-delete (call! "stdlib/picker-keymap"
                                       (lambda (place show) (when place (help/open-place! pane place))))
                                "ctrl-t" "ctrl-v" "ctrl-s")
                #:prompt "help: " #:render help/render-rows))

(define (help/run pane arg)
  (let ([text (help/query pane arg)])
    (if text
        (help/look-up! pane text)
        (help/pick! pane (help/entries)))))

(define-typed-command! "help"
  "Show the manual's entry for a name or a key, or pick one."
  help/run
  #:aliases '("h") #:complete "help:names" #:usage "[<name or key>]")

(register-completion-source! "help:names"
  (lambda (id input cursor) (completion-emit! id (help/names)))
  #:target 'minibuf #:match 'fuzzy)

;; ── Inside a help page ────────────────────────────────────────────────────────

(define-command! "help/follow-link"
  "Follow the link under the cursor in a help page."
  (lambda (pane)
    (help/check-pane pane)
    (let* ([line (pane-cursor-line pane)]
           [col (- (call! "stdlib/cursor-char-offset" (pane-selections pane))
                   (line->char-offset pane line))]
           [target (help/link-at (list-ref (buffer-lines pane) line) col)])
      (cond
        [(not target) (log! 'info "help: no link under the cursor")]
        [(help/external? target) (call! "stdlib/open-externally!" target)]
        [else (help/visit! pane (help/link-place (unbox help/*page*) target))]))))

(define-command! "help/back"
  "Go back to the help page shown before this one."
  (lambda (pane) (help/step! pane help/*back* help/*forward*)))

(define-command! "help/forward"
  "Show again the help page left by going back."
  (lambda (pane) (help/step! pane help/*forward* help/*back*)))

(bind-key! 'normal "enter" "help/follow-link" #:keymap help/keymap)
(bind-key! 'normal "[" "help/back" #:keymap help/keymap)
(bind-key! 'normal "]" "help/forward" #:keymap help/keymap)
