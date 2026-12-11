;;; core:markdown — render.scm. See docs/architecture.md.

(define md-preview/source "markdown-preview")

(define (md-preview/clear! pane)
  (set-conceals! pane md-preview/source '())
  (set-line-backgrounds! pane md-preview/source '())
  (set-extra-highlights! pane md-preview/source '()))

(define (md-preview/render-ranges pane line-count)
  (let ([shown (buffer-viewport-ranges pane)])
    (append (map (lambda (range)
                   (hash 'start-line (max 0 (- (hashmap-ref range 'start-line) 1))
                         'end-line (min line-count (+ (hashmap-ref range 'end-line) 1))))
                 (hashmap-ref shown 'ranges))
            (hashmap-ref shown 'headers))))

(define (md-preview/line-of pane) (lambda (char) (char-offset->line pane char)))

;;; `(line-of char)` gives a char's line, `(info line)` a line's `(start-char . text)`, and
;;; `(load! range)` reads a line range's infos in one call.
(define-record-type <md-preview/lines>
  (md-preview/lines line-of info load!)
  md-preview/lines?
  (line-of md-preview/lines-line-of)
  (info md-preview/lines-info)
  (load! md-preview/lines-load!))

(define (md-preview/line-reader pane)
  (let ([seen (box (hash))])
    (md-preview/lines
      (md-preview/line-of pane)
      (lambda (line)
        (or (hashmap-ref/default (unbox seen) line #f)
            (let ([info (cons (line->char-offset pane line)
                              (car (buffer-lines pane #:range (hash 'start-line line
                                                                    'end-line (+ line 1)))))])
              (md-preview/box-insert! seen line info)
              info)))
      (lambda (range)
        (let ([first (hashmap-ref range 'start-line)])
          (when (< first (hashmap-ref range 'end-line))
            (let loop ([line first]
                       [start (line->char-offset pane first)]
                       [texts (buffer-lines pane #:range range)])
              (unless (null? texts)
                (unless (hashmap-contains? (unbox seen) line)
                  (md-preview/box-insert! seen line (cons start (car texts))))
                (loop (+ line 1) (+ start (string-length (car texts)) 1) (cdr texts))))))))))

;;; The matches of `query` over `pane`'s `language` layers on `ranges`, none without that grammar.
(define (md-preview/captures pane language query ranges)
  (if (language-has-grammar? language)
      (syntax-captures pane language query #:ranges ranges)
      '()))

(define (md-preview/fence-contents matches)
  (map car (filter (lambda (m) (equal? (car (car m)) "fence-content")) matches)))

(define (md-preview/fence-zones contents)
  (let loop ([cs contents] [reach -1] [zones '()])
    (cond
      [(null? cs) (reverse zones)]
      [(>= (md-preview/capture-start (car cs)) reach)
       (loop (cdr cs) (md-preview/capture-end (car cs)) (cons (car cs) zones))]
      [else (loop (cdr cs) reach zones)])))

(define (md-preview/root-continuation? capture contents)
  (and (equal? (car capture) "fence-continuation")
       (= 1 (count (lambda (content) (md-preview/inside? capture content)) contents))))

(define (md-preview/outside-fences matches zones contents)
  (let loop ([ms matches] [zones zones] [kept '()])
    (if (null? ms)
        (reverse kept)
        (let ([first (car (car ms))])
          (cond
            [(and (pair? zones)
                  (< (md-preview/capture-end (car zones)) (md-preview/capture-start first)))
             (loop ms (cdr zones) kept)]
            [(and (pair? zones)
                  (md-preview/inside? first (car zones))
                  (not (md-preview/root-continuation? first contents)))
             (loop (cdr ms) zones kept)]
            [else (loop (cdr ms) zones (cons (car ms) kept))])))))

;;; Each of `conceals`, which come sorted by start, cut at the end of the line it starts on.
(define (md-preview/clamped line-of line-info conceals)
  (let loop ([cs conceals] [line-end -1] [out '()])
    (if (null? cs)
        (reverse out)
        (let* ([c (car cs)]
               [start (md-preview/conceal-start c)]
               [line-end (if (<= start line-end)
                             line-end
                             (md-preview/line-end (line-info (line-of start))))])
          (loop (cdr cs)
                line-end
                (cons (if (<= (md-preview/conceal-end c) line-end)
                          c
                          (md-preview/conceal start line-end (md-preview/conceal-text c) (md-preview/conceal-scope c)
                                              (md-preview/conceal-reveal c)))
                      out))))))

;;; `conceals` as the preview draws them: in `md-preview/conceal-before?` order, clamped.
(define (md-preview/drawn line-of line-info conceals)
  (md-preview/clamped line-of line-info (list-sort md-preview/conceal-before? conceals)))

;;; `(load! range)` reads ahead the lines of a range `line-info` will be asked for.
(define (md-preview/elements blocks inline-captures ranges line-of line-info load! line-count rule-width)
  (for-each load! ranges)
  (let* ([contents (md-preview/fence-contents blocks)]
         [zones (md-preview/fence-zones contents)]
         [groups (md-preview/group (md-preview/outside-fences blocks zones contents))]
         [elements (md-preview/block-elements groups ranges line-of line-info rule-width)]
         [table-runs (md-preview/runs-of groups "table")]
         [table-spans (map (lambda (run) (md-preview/extent (car run))) table-runs)]
         [table-reveals (let ([reveals (map (lambda (run) (md-preview/line-span line-of (car run)))
                                            table-runs)])
                          (for-each load! reveals)
                          reveals)]
         [table-reveal (lambda (start)
                         (let loop ([spans table-spans] [reveals table-reveals])
                           (cond
                             [(null? spans) #f]
                             [(<= (car (car spans)) start (cdr (car spans))) (car reveals)]
                             [else (loop (cdr spans) (cdr reveals))])))]
         [inline-ranges (append ranges table-reveals)]
         [inline (if (language-has-grammar? "markdown.inline")
                     (list-sort md-preview/conceal-before? (md-preview/inline-elements
                             (md-preview/outside-fences (inline-captures inline-ranges) zones contents)
                             line-of line-info table-reveal))
                     '())]
         [tables (md-preview/table-elements table-runs table-spans table-reveals inline ranges
                                            line-of line-info line-count)])
    (md-preview/found
     (map md-preview/conceal->hash
          (md-preview/clamped line-of line-info
                              (list-merge md-preview/conceal-before?
                                (list-merge md-preview/conceal-before?
                                  (list-sort md-preview/conceal-before? (md-preview/found-conceals elements))
                                  tables)
                                inline)))
     (md-preview/found-bands elements)
     (md-preview/found-highlights elements))))

(define (md-preview/draw! pane ranges line-count rule-width)
  (let* ([lines (md-preview/line-reader pane)]
         [blocks (syntax-captures pane "markdown" md-preview/block-query #:ranges ranges)]
         [found (md-preview/elements
                  blocks
                  (lambda (inline-ranges)
                    (syntax-captures pane "markdown.inline" md-preview/inline-query
                                     #:ranges inline-ranges))
                  ranges (md-preview/lines-line-of lines) (md-preview/lines-info lines)
                  (md-preview/lines-load! lines) line-count rule-width)])
    (set-conceals! pane md-preview/source (md-preview/found-conceals found) #:overlaps 'drop)
    (set-line-backgrounds! pane md-preview/source (md-preview/found-bands found))
    (set-extra-highlights! pane md-preview/source (md-preview/found-highlights found))))

(define (md-preview/render-buffer! pane rule-width)
  (let ([entry (md-preview/entry pane)])
    (when (and entry
               (md-preview/buffer-state-enabled? entry)
               (equal? (md-preview/buffer-state-generation entry) (buffer-generation pane)))
      (let* ([line-count (buffer-line-count pane)]
             [ranges (md-preview/render-ranges pane line-count)])
        (unless (null? ranges)
          (md-preview/draw! pane ranges line-count rule-width))))))
