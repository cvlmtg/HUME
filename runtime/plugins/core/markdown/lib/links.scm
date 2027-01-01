;;; core:markdown — links.scm. See docs/links.md.

;;; See docs/links.md's "Link paste".
(define (md-links/paste-link pane pasted previous)
  (and previous
       (not (string-contains previous "\n"))
       (not (string-contains previous "["))
       (not (string-contains previous "]"))
       (not (string-suffix? "\\" previous))
       (not (call! "stdlib/url?" previous))
       (let ([destination (md-links/destination pane pasted)])
         (and destination (string-append "[" previous "](" destination ")")))))

(define (md-links/destination pane pasted)
  (cond
    [(call! "stdlib/url?" pasted) (md-destinations/encode pasted)]
    [(or (string-prefix? "#" pasted) (string-contains pasted "\n")) #f]
    [else
     (let* ([parts (call! "stdlib/split-fragment" pasted)]
            [path (md-destinations/linked pane (car parts))])
       (and path
            (md-destinations/encode
              (if (cdr parts) (string-append path "#" (cdr parts)) path))))]))

(define md-links/inline-query
  (string-append
    "(inline_link (link_destination) @destination) @inline\n"
    "(image (link_destination) @destination) @inline\n"
    "(uri_autolink) @url\n"
    "(email_autolink) @email\n"
    "[(full_reference_link) (collapsed_reference_link) (shortcut_link)] @reference\n"))

(define md-links/heading-query
  (string-append
    "(atx_heading (inline) @text) @atx\n"
    "(setext_heading (paragraph (inline) @text)) @setext\n"))

(define md-links/slug-chars (regex "[\\p{L}\\p{N}_ -]+"))

(define-record-type <md-links/wait>
  (md-links/wait pane fragment generation timer)
  md-links/wait?
  (pane md-links/wait-pane)
  (fragment md-links/wait-fragment)
  (generation md-links/wait-generation)
  (timer md-links/wait-timer))

;;; The follow waiting for its buffer's tree, or `#f`. See docs/links.md's "Following links".
(define md-links/*waiting* (box #f))
(define md-links/parse-wait-ms 1000)

(define (md-links/text pane capture)
  (buffer-text pane #:range (hash 'start-char (md-preview/capture-start capture)
                                  'end-char (md-preview/capture-end capture))))

;;; The inline conceals drawn on the lines `captures` lie on, in drawing order.
(define (md-links/conceals target captures)
  (let* ([reader (md-preview/line-reader target)]
         [line-of (md-preview/lines-line-of reader)]
         [line-info (md-preview/lines-info reader)])
    (md-preview/drawn line-of line-info
      (md-preview/inline-elements
        (md-preview/captures target "markdown.inline" md-preview/inline-query
                             (map (lambda (c) (md-preview/line-span line-of c)) captures))
        line-of line-info (lambda (start) #f)))))

;;; `text`, the buffer's text from offset `start`, as the preview shows it once `conceals` apply.
(define (md-links/shown-text text start conceals)
  (md-preview/shown-text (cons start (+ start (string-length text))) conceals
                         (md-preview/line-slicer (cons start text))))

;;; The match of the innermost link holding `head`, or `#f`: its kind first, the text it targets last.
(define (md-links/link-at pane head)
  (let ([line (char-offset->line pane head)])
    (md-preview/innermost
      (map (lambda (found)
             (if (equal? (car (car found)) "reference") (list (md-links/bracketed pane (car found))) found))
           (md-preview/captures pane "markdown.inline" md-links/inline-query
                                (list (hash 'start-line line 'end-line (+ line 1)))))
      head
      (+ head 1)
      car)))

(define (md-links/link-under-cursor pane)
  (md-links/link-at pane (call! "stdlib/cursor-char-offset" (pane-selections pane))))

;;; `capture` widened over one more pair of brackets around it. See docs/links.md's "Following links".
(define (md-links/bracketed pane capture)
  (let ([start (md-preview/capture-start capture)]
        [end (md-preview/capture-end capture)])
    (if (and (> start 0)
             (let ([text (buffer-text pane #:range (hash 'start-char (- start 1) 'end-char (+ end 1)))])
               (and (string-prefix? "[[" text) (string-suffix? "]]" text))))
        (list (car capture) (- start 1) (+ end 1))
        capture)))

;;; What the link `match` targets, as shown, an angle destination's `<` `>` dropped.
(define (md-links/target pane match)
  (let* ([capture (last match)]
         [text (md-links/shown-text (md-links/text pane capture) (md-preview/capture-start capture)
                                    (md-links/conceals pane (list capture)))])
    (if (and (string-prefix? "<" text) (string-suffix? ">" text))
        (substring text 1 (- (string-length text) 1))
        text)))

;;; Asks the language server for the definition, or returns `#f` when none can answer.
(define (md-links/ask-server! pane)
  (and (name-exists? "lsp/goto-definition")
       (not (hashmap-ref (lsp-route pane #:method "textDocument/definition") 'err))
       (begin (call! "lsp/goto-definition" pane) #t)))

(define (md-links/slug text)
  (let ([lower (string-downcase text)])
    (string-map
      (lambda (c) (if (char=? c #\space) #\- c))
      (apply string-append (map (lambda (span) (substring lower (car span) (cdr span)))
                                (string-matches lower md-links/slug-chars))))))

;;; A heading's shown text, an ATX heading's closing `#`s dropped, given its own `conceals`.
(define (md-links/heading-text target match conceals)
  (let* ([capture (cadr match)]
         [raw (md-links/text target capture)]
         [closing (and (equal? (car (car match)) "atx") (md-headings/closing-cols raw 0))]
         [kept (if closing (substring raw 0 (car closing)) raw)])
    (string-trim-both (md-links/shown-text kept (md-preview/capture-start capture) conceals))))

;;; Each heading of `target` in order, as `(name . start)`. See docs/links.md's "Following links".
(define (md-links/named-headings target)
  (let* ([matches (syntax-captures target "markdown" md-links/heading-query)]
         [texts (map cadr matches)]
         [owned (md-preview/bucket (map md-preview/extent texts)
                                   (md-links/conceals target texts)
                                   md-preview/conceal-start)]
         [counts (box (hash))])
    (map (lambda (match conceals)
           (let* ([slug (md-links/slug (md-links/heading-text target match conceals))]
                  [n (or (hashmap-ref/default (unbox counts) slug #f) 0)])
             (md-preview/box-insert! counts slug (+ n 1))
             (cons (if (= n 0) slug (string-append slug "-" (number->string n)))
                   (md-preview/capture-start (car match)))))
         matches
         owned)))

(define md-links/line-pattern (regex "^L[1-9][0-9]*(?:-L[0-9]+)?$"))

;;; The start of the line `fragment` names, such as `L12` or `L12-L20`, or `#f`. See docs/links.md's
;;; "Following links".
(define (md-links/line-at target fragment)
  (and (pair? (string-matches fragment md-links/line-pattern))
       (let ([line (string->number (substring fragment 1 (or (string-contains fragment "-")
                                                             (string-length fragment))))])
         (and line
              (line->char-offset target (- (min line (buffer-line-count target)) 1))))))

;;; See docs/links.md's "Following links".
(define (md-links/heading-at target fragment)
  (let ([wanted (string-downcase fragment)])
    (and (language-has-grammar? "markdown")
         (md-preview/markdown-buffer? target)
         (let ([named (assoc wanted (md-links/named-headings target))])
           (and named (cdr named))))))

(define (md-links/warn-missed fragment)
  (log! 'warning (string-append "markdown: no heading #" fragment)))

(define (md-links/goto! pane target offset)
  (goto-location! pane (hash 'target target 'char-offset offset)))

(define (md-links/stop-waiting!)
  (let ([waiting (unbox md-links/*waiting*)])
    (when waiting
      (let ([timer (md-links/wait-timer waiting)])
        (when timer (cancel-timer! timer)))
      (set-box! md-links/*waiting* #f))))

(define (md-links/warn-waiting!)
  (let ([waiting (unbox md-links/*waiting*)])
    (md-links/warn-missed (md-links/wait-fragment waiting))
    (set-box! md-links/*waiting*
              (md-links/wait (md-links/wait-pane waiting) (md-links/wait-fragment waiting)
                             (md-links/wait-generation waiting) #f))))

;;; Whether a parse of `target` may still bring the heading. See docs/links.md's "Following links".
(define (md-links/may-parse? target)
  (let ([entry (md-preview/entry target)])
    (and (language-has-grammar? "markdown")
         (member (get-buffer-option target 'language) '("markdown" ""))
         (not (and entry (equal? (md-preview/buffer-state-generation entry) (buffer-generation target)))))))

;;; Shows `target` at the line or heading `encoded` names, or at its start. See docs/links.md's "Following links".
(define (md-links/show! pane target encoded)
  (let* ([fragment (and encoded (not (equal? encoded "")) (md-destinations/decode encoded))]
         [offset (and fragment (or (md-links/line-at target fragment)
                                   (md-links/heading-at target fragment)))])
    (cond
      [offset (md-links/goto! pane target offset)]
      [(and fragment (md-links/may-parse? target))
       (let ([shown (md-links/goto! pane target 0)])
         (set-box! md-links/*waiting*
                   (md-links/wait shown fragment (buffer-generation shown)
                                   (after! md-links/parse-wait-ms md-links/warn-waiting!))))]
      [else
       (when fragment (md-links/warn-missed fragment))
       (md-links/goto! pane target 0)])
    #t))

(define (md-links/follow-waiting! buffer)
  (let ([waiting (unbox md-links/*waiting*)])
    (when (and waiting (equal? (pane-buffer (md-links/wait-pane waiting)) (pane-buffer buffer)))
      (md-links/stop-waiting!)
      (let ([pane (md-links/wait-pane waiting)]
            [fragment (md-links/wait-fragment waiting)])
        (when (and (pane-live? pane)
                   (equal? (buffer-generation pane) (md-links/wait-generation waiting))
                   (= 0 (call! "stdlib/cursor-char-offset" (pane-selections pane))))
          (let ([offset (md-links/heading-at pane fragment)])
            (cond
              [offset (md-links/goto! pane pane offset)]
              [(md-links/wait-timer waiting) (md-links/warn-missed fragment)])))))))

(define (md-links/follow-target! pane target)
  (let ([parts (call! "stdlib/split-fragment" target)])
    (cond
      [(string-prefix? "#" target) (md-links/show! pane pane (cdr parts))]
      [(not (name-exists? "paths/open-file!"))
       (error "markdown: following this link needs (load-plugin! \"core:paths\") in init.scm")]
      [(call! "stdlib/url?" target) (call! "stdlib/open-externally!" target) #t]
      [else
       (let* ([named (md-destinations/decode (car parts))]
              [path (md-destinations/resolve pane named)])
         (cond
           [(not path)
            (error (if (call! "stdlib/network-path?" named)
                       (string-append "markdown: " target " is a network path. Open it with :e")
                       (string-append "markdown: a buffer with no file can't follow " target)))]
           [(call! "paths/open-file!" path)
            => (lambda (buffer) (md-links/show! pane buffer (cdr parts)))]
           [else #t]))])))

;;; Follows the link `match`, or returns `#f` for a reference no server can answer.
(define (md-links/follow-match! pane match)
  (let ([kind (car (car match))])
    (cond
      [(equal? kind "reference") (md-links/ask-server! pane)]
      [(equal? kind "email")
       (md-links/follow-target! pane (string-append "mailto:" (md-links/target pane match)))]
      [else (md-links/follow-target! pane (md-links/target pane match))])))

;;; See docs/links.md's "Following links".
(define (md-links/follow! pane)
  (md-links/stop-waiting!)
  (let ([match (md-links/link-under-cursor pane)])
    (and match (md-links/follow-match! pane match))))

;;; `md-links/follow!`, then the text of a link it left as in any buffer. See docs/links.md's
;;; "Following links".
(define (md-links/follow-or-read! pane)
  (md-links/stop-waiting!)
  (let ([match (md-links/link-under-cursor pane)])
    (and match
         (or (md-links/follow-match! pane match)
             (and (name-exists? "paths/follow-text!")
                  (call! "paths/follow-text!" pane))))))
