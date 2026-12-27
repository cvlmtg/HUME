;;; core:colorizer — palette.scm. See README.md.

(define colorizer/palette-language "toml")

(define colorizer/palette-table
  (regex "(?m)(?-i)^[ \\t]*\\[[ \\t]*palette[ \\t]*\\][^\\n]*\\n(?:[ \\t]*(?:[^\\[ \\t\\n][^\\n]*)?\\n)*"))

(define colorizer/palette-entry
  (regex "(?m)^[ \\t]*(?:\"[^\"\\\\\\n]+\"|'[^'\\n]+'|[A-Za-z0-9_-]+)[ \\t]*=[ \\t]*[\"']#"))

(define (colorizer/palette-key text start)
  (let ([k (colorizer/code-at text start)])
    (cond
      [(colorizer/space-code? k) (colorizer/palette-key text (+ start 1))]
      [(or (= k 34) (= k 39))
       (substring text (+ start 1) (colorizer/quote-end text start))]
      [else
       (let bare ([end start])
         (if (colorizer/word-code? (colorizer/code-at text end))
             (bare (+ end 1))
             (substring text start end)))])))

(define (colorizer/palette-entries text)
  (fold (lambda (hit entries)
          (let ([piece (colorizer/hex-piece text (- (cdr hit) 1) 0 #t)])
            (if piece
                (hashmap-set entries (colorizer/palette-key text (car hit)) (caddr piece))
                entries)))
        (hash)
        (string-matches text colorizer/palette-entry)))

(define-record-type <colorizer/palette>
  (colorizer/palette table colors)
  colorizer/palette?
  (table colorizer/palette-table-text)
  (colors colorizer/palette-colors))

;;; `buffer`'s palette, or #f; `last` is the one read before: README.md, "Palette names".
(define (colorizer/read-palette buffer language max-chars last)
  (let ([table (and (equal? language colorizer/palette-language)
                    (buffer-search buffer colorizer/palette-table))])
    (and table
         (<= (- (hashmap-ref table 'end-char) (hashmap-ref table 'start-char)) max-chars)
         (let ([text (buffer-text buffer #:range table)])
           (if (and last (equal? text (colorizer/palette-table-text last)))
               last
               (let ([colors (colorizer/palette-entries text)])
                 (and (not (hashmap-empty? colors)) (colorizer/palette text colors))))))))
