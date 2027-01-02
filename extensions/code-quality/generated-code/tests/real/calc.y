%{
int yylex(void); void yyerror(const char *s);
%}
%token NUM
%%
sum: NUM { $$ = $1; }
   | sum '+' NUM { $$ = $1 + $3; }
   ;
%%
int twice(int a) { return a * 2; }
